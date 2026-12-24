#!/usr/bin/env node
import * as NodeRuntime from "@effect/platform-node/NodeRuntime";
import * as NodeServices from "@effect/platform-node/NodeServices";
import {
  BUILT_IN_BOT_PET_SHEET_STATES,
  BOT_PET_CELL_SIZE,
  BOT_PET_COLUMNS,
  BOT_PET_STATE_FALLBACKS,
  BOT_PET_FRAME_MS,
  BUILT_IN_BOT_PET_IDS,
  botPetStateLoop,
  type BuiltInBotPetId,
  type BuiltInBotPetSheetState,
} from "@t3tools/contracts/botPets";
import * as Command from "effect/cli/Command";
import * as Flag from "effect/cli/Flag";
import * as Config from "effect/Config";
import * as Console from "effect/Console";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Result from "effect/Result";
import * as Schema from "effect/Schema";

import {
  assembleSheet,
  bodySize,
  cutFrames,
  decodePng,
  encodePng,
  layoutStates,
  measureBotPetBody,
  sheetStates,
  type RgbaImage,
} from "../src/bots/pets/PetSheet.ts";
import { animatedPng, contactSheet } from "./petSheetReview.ts";

export class PetSheetsFailedError extends Schema.TaggedError<PetSheetsFailedError>()(
  "PetSheetsFailedError",
  { failed: Schema.Number },
) {
  override get message(): string {
    return `${this.failed} pet art file(s) could not be used.`;
  }
}

const MIN_ART_SIZE = 1024;
// One motion's frames drawn further apart in size than this are probably not one motion.
const FRAME_SIZE_SPREAD = 0.1;
// A state drawn further from idle's size than this makes the pet grow or shrink between states.
const STATE_SIZE_SPREAD = 0.05;

const percent = (ratio: number) => `${Math.round(ratio * 100)}%`;

/** Reads one state's art: a square image on magenta split into a 2 x 2 grid of frames. */
const readStateArt = Effect.fn("readStateArt")(function* (file: string, label: string) {
  const fileSystem = yield* FileSystem.FileSystem;
  const raw = yield* decodePng(yield* fileSystem.readFile(file));
  if (raw.width !== raw.height) {
    yield* Console.warn(`${label}: ${raw.width} x ${raw.height} is not square.`);
  }
  if (Math.min(raw.width, raw.height) < MIN_ART_SIZE) {
    yield* Console.warn(`${label}: smaller than ${MIN_ART_SIZE} pixels.`);
  }
  const frames = yield* cutFrames(raw, { columns: 2, rows: 2 });
  const sizes = frames.map(bodySize);
  const spread = Math.max(...sizes) / Math.min(...sizes) - 1;
  if (spread > FRAME_SIZE_SPREAD) {
    yield* Console.warn(`${label}: frame bodies differ in size by ${percent(spread)}.`);
  }
  return frames;
});

/**
 * Pixels of the old sheet per unit of the new art: the old frames are sized so their body matches
 * the new art's, by idle when idle was redrawn, else by the median of the redrawn states.
 */
const oldSheetUnit = (
  old: ReadonlyArray<ReadonlyArray<RgbaImage>>,
  drawn: ReadonlyMap<BuiltInBotPetSheetState, ReadonlyArray<RgbaImage>>,
  oldCell: number,
) => {
  const ratios = [...drawn]
    .filter(([state]) => !drawn.has("idle") || state === "idle")
    .map(([state, frames]) => {
      const before = old[BUILT_IN_BOT_PET_SHEET_STATES.indexOf(state)]!;
      return bodySize(before[0]!) / (bodySize(frames[0]!) / frames[0]!.width);
    })
    .toSorted((left, right) => left - right);
  return ratios[Math.floor(ratios.length / 2)] ?? oldCell;
};

/**
 * Builds each built-in pet's sheet from new state art where given and its current sheet
 * elsewhere, at one scale per pet, and writes review images for every redrawn state.
 */
export const processPetSheets = Effect.fn("processPetSheets")(function* (input: {
  /** `<pet>/<state>.png` art on magenta, each a 2 x 2 grid of frames. */
  readonly art: Option.Option<string>;
  readonly sheets: string;
  readonly cellSize: number;
  readonly review: string;
}) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  let failed = 0;
  for (const petId of BUILT_IN_BOT_PET_IDS) {
    const sheetPath = path.join(input.sheets, `${petId}.png`);
    const sheet = yield* decodePng(yield* fileSystem.readFile(sheetPath));
    const oldCellSize = sheet.width / BOT_PET_COLUMNS;
    // A sheet made before a state was added has fewer rows; that state plays its fallback's frames.
    const oldStates = yield* sheetStates(
      sheet,
      Math.min(BUILT_IN_BOT_PET_SHEET_STATES.length, (sheet.height / oldCellSize) * 2),
    );
    const old = BUILT_IN_BOT_PET_SHEET_STATES.map(
      (state, index) =>
        oldStates[index] ??
        oldStates[BUILT_IN_BOT_PET_SHEET_STATES.indexOf(BOT_PET_STATE_FALLBACKS[state] ?? "idle")]!,
    );
    const drawn = new Map<BuiltInBotPetSheetState, ReadonlyArray<RgbaImage>>();
    for (const state of BUILT_IN_BOT_PET_SHEET_STATES) {
      if (Option.isNone(input.art)) break;
      const file = path.join(input.art.value, petId, `${state}.png`);
      if (!(yield* fileSystem.exists(file))) continue;
      const frames = yield* readStateArt(file, `${petId}/${state}`).pipe(Effect.result);
      if (Result.isFailure(frames)) {
        failed += 1;
        yield* Console.error(`${petId}/${state}: ${frames.failure.message} Kept the old frames.`);
        continue;
      }
      drawn.set(state, frames.success);
    }
    const oldCell = oldCellSize;
    if (drawn.size === 0 && oldCell === input.cellSize) continue;

    const unit = oldSheetUnit(old, drawn, oldCell);
    const states = layoutStates(
      BUILT_IN_BOT_PET_SHEET_STATES.map((state, index) => {
        const frames = drawn.get(state);
        return frames === undefined
          ? { frames: old[index]!, unit }
          : { frames, unit: frames[0]!.width };
      }),
      input.cellSize,
    );
    yield* reportStateSizes(petId, states);
    const bytes = encodePng(assembleSheet(states));
    yield* fileSystem.writeFile(sheetPath, bytes);
    const body = yield* measureBotPetBody(yield* decodePng(bytes));
    yield* Console.log(`${petId}: ${bytes.byteLength} bytes, body`, body);

    if (drawn.size === 0) continue;
    yield* fileSystem.makeDirectory(input.review, { recursive: true });
    const changed = BUILT_IN_BOT_PET_SHEET_STATES.flatMap((state, index) =>
      drawn.has(state) ? [{ state, before: old[index]!, after: states[index]! }] : [],
    );
    yield* fileSystem.writeFile(
      path.join(input.review, `${petId}.png`),
      encodePng(contactSheet(changed)),
    );
    for (const { state, after } of changed) {
      const order = botPetStateLoop(petId, state) === "cycle" ? [0, 1, 2, 3] : [0, 1, 2, 3, 2, 1];
      yield* fileSystem.writeFile(
        path.join(input.review, `${petId}-${state}.png`),
        animatedPng(
          order.map((frame) => after[frame]!),
          BOT_PET_FRAME_MS,
        ),
      );
    }
    yield* Console.log(
      `${petId}: review in ${input.review}, contact sheet rows ${changed.map(({ state }) => state).join(", ")}`,
    );
  }
  if (failed > 0) return yield* new PetSheetsFailedError({ failed });
});

/** Logs each state's resting size against idle's, warning when one would resize the pet. */
const reportStateSizes = Effect.fn("reportStateSizes")(function* (
  petId: BuiltInBotPetId,
  states: ReadonlyArray<ReadonlyArray<RgbaImage>>,
) {
  const idle = bodySize(states[0]![0]!);
  const ratios = states.map((frames) => bodySize(frames[0]!) / idle);
  yield* Console.log(
    `${petId} size against idle: ${BUILT_IN_BOT_PET_SHEET_STATES.map((state, index) => `${state} ${percent(ratios[index]!)}`).join(", ")}`,
  );
  for (const [index, state] of BUILT_IN_BOT_PET_SHEET_STATES.entries()) {
    // A wheel or a swim changes the drawn area by design.
    if (botPetStateLoop(petId, state) === "cycle") continue;
    if (Math.abs(ratios[index]! - 1) > STATE_SIZE_SPREAD) {
      yield* Console.warn(`${petId}/${state}: drawn at ${percent(ratios[index]!)} of idle's size.`);
    }
  }
});

const command = Command.make(
  "process-pet-sheets",
  {
    art: Flag.Directory("art", { mustExist: true }).pipe(
      Flag.withDescription(
        "Folder of <pet>/<state>.png art on magenta, each a 2 x 2 grid of frames. Without it, only the cell size changes.",
      ),
      Flag.optional,
    ),
    sheets: Flag.Directory("sheets").pipe(
      Flag.withDescription("Folder of the pet sheets to update. Defaults to the web app's."),
      Flag.optional,
    ),
    cell: Flag.Int("cell").pipe(
      Flag.withDescription("Pixels per frame of the written sheets."),
      Flag.withDefault(BOT_PET_CELL_SIZE),
    ),
    review: Flag.Directory("review").pipe(
      Flag.withDescription("Where review images go. Defaults to $TMPDIR/pet-redraw."),
      Flag.optional,
    ),
  },
  ({ art, sheets, cell, review }) =>
    Effect.gen(function* () {
      const path = yield* Path.Path;
      const webPets = path.resolve(import.meta.dirname, "../../web/public/bots/pets");
      yield* processPetSheets({
        art,
        sheets: Option.getOrElse(sheets, () => webPets),
        cellSize: cell,
        review: Option.isSome(review)
          ? review.value
          : path.join(
              yield* Config.NonEmptyString("TMPDIR").pipe(Config.withDefault("/tmp")),
              "pet-redraw",
            ),
      });
    }),
).pipe(Command.withDescription("Build the built-in pet sheets from per-state art."));

if (import.meta.main) {
  Command.run(command, { version: "0.0.0" }).pipe(
    Effect.provide(NodeServices.layer),
    NodeRuntime.runMain,
  );
}
