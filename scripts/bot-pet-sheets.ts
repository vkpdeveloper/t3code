#!/usr/bin/env node

// Bot pet sprite sheets: 8 columns by 5 rows, each row two states of four frames, in the order of
// BOT_PET_STATES in packages/client-runtime/src/bots.ts. Art arrives on a flat #FF00FF background.

import * as NodeRuntime from "@effect/platform-node/NodeRuntime";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { BOT_PET_SPECIES } from "@t3tools/contracts";
import * as Console from "effect/Console";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import { Argument, Command, Flag } from "effect/cli";
import sharp from "sharp";

export const SHEET_COLUMNS = 8;
export const SHEET_ROWS = 5;
const FRAMES_PER_STATE = 4;
const FRAME_SIZE = 64;
// Anti-aliased edges leave near-magenta pixels; treat them as background too.
const KEY_TOLERANCE = 60;
const OUTPUT_DIRECTORY = "apps/web/public/pets";

type Species = (typeof BOT_PET_SPECIES)[number];

export class PetSheetError extends Schema.TaggedError<PetSheetError>()("PetSheetError", {
  stage: Schema.Literals(["read", "validate", "render", "write"]),
  detail: Schema.String,
  cause: Schema.optional(Schema.Defect()),
}) {
  override get message(): string {
    return `Pet sheet ${this.stage} failed: ${this.detail}`;
  }
}

/**
 * Clears every pixel near #FF00FF in an RGBA buffer, in place. Edge pixels blended with the
 * background lose that magenta share as transparency, so sprites keep no pink fringe; pixels
 * inside a sprite are never touched, so pink and purple art survives.
 */
export function keyOutMagenta(rgba: Uint8Array, width: number): void {
  for (let index = 0; index < rgba.length; index += 4) {
    const distance = 255 - rgba[index]! + rgba[index + 1]! + (255 - rgba[index + 2]!);
    if (distance <= KEY_TOLERANCE) rgba.fill(0, index, index + 4);
  }
  const keyed = (pixel: number) =>
    pixel >= 0 && pixel * 4 < rgba.length && rgba[pixel * 4 + 3] === 0;
  for (let pixel = 0; pixel * 4 < rgba.length; pixel++) {
    const index = pixel * 4;
    if (rgba[index + 3] === 0) continue;
    const x = pixel % width;
    const onEdge =
      (x > 0 && keyed(pixel - 1)) ||
      (x < width - 1 && keyed(pixel + 1)) ||
      keyed(pixel - width) ||
      keyed(pixel + width);
    if (!onEdge) continue;
    const spill = Math.min(rgba[index]!, rgba[index + 2]!) - rgba[index + 1]!;
    if (spill <= 0) continue;
    rgba[index] = rgba[index]! - spill;
    rgba[index + 2] = rgba[index + 2]! - spill;
    rgba[index + 3] = Math.round(rgba[index + 3]! * (1 - spill / 255));
  }
}

/** Frame cells left fully transparent, as "row,column"; a missing pose is a broken sheet. */
export function emptyFrames(rgba: Uint8Array, width: number, height: number): Array<string> {
  const frameWidth = width / SHEET_COLUMNS;
  const frameHeight = height / SHEET_ROWS;
  const empty: Array<string> = [];
  for (let row = 0; row < SHEET_ROWS; row++) {
    for (let column = 0; column < SHEET_COLUMNS; column++) {
      let opaque = false;
      for (let y = row * frameHeight; y < (row + 1) * frameHeight && !opaque; y++) {
        for (let x = column * frameWidth; x < (column + 1) * frameWidth; x++) {
          if (rgba[(y * width + x) * 4 + 3]! > 0) {
            opaque = true;
            break;
          }
        }
      }
      if (!opaque) empty.push(`${row + 1},${column + 1}`);
    }
  }
  return empty;
}

const optimizeSheet = Effect.fn("petSheets.optimizeSheet")(function* (input: Buffer) {
  const raw = yield* Effect.tryPromise({
    try: () => sharp(input).ensureAlpha().raw().toBuffer({ resolveWithObject: true }),
    catch: (cause) => new PetSheetError({ stage: "read", detail: "not an image", cause }),
  });
  const { width, height } = raw.info;
  if (width % SHEET_COLUMNS !== 0 || height % SHEET_ROWS !== 0) {
    return yield* new PetSheetError({
      stage: "validate",
      detail: `${width}x${height} does not split into ${SHEET_COLUMNS} columns and ${SHEET_ROWS} rows`,
    });
  }
  if (width / SHEET_COLUMNS !== height / SHEET_ROWS) {
    return yield* new PetSheetError({
      stage: "validate",
      detail: `frames are ${width / SHEET_COLUMNS}x${height / SHEET_ROWS}; they must be square`,
    });
  }
  const pixels = new Uint8Array(raw.data);
  keyOutMagenta(pixels, width);
  const empty = emptyFrames(pixels, width, height);
  if (empty.length > 0) {
    return yield* new PetSheetError({
      stage: "validate",
      detail: `empty frames at row,column ${empty.join(" ")}`,
    });
  }
  return yield* Effect.tryPromise({
    try: () =>
      sharp(Buffer.from(pixels), { raw: { width, height, channels: 4 } })
        .resize(SHEET_COLUMNS * FRAME_SIZE, SHEET_ROWS * FRAME_SIZE, { kernel: "lanczos3" })
        .png({ compressionLevel: 9, palette: true })
        .toBuffer(),
    catch: (cause) => new PetSheetError({ stage: "render", detail: "could not encode", cause }),
  });
});

const writeSheet = Effect.fn("petSheets.writeSheet")(function* (pet: string, png: Buffer) {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const target = path.join(OUTPUT_DIRECTORY, `${pet}.png`);
  yield* fs.makeDirectory(OUTPUT_DIRECTORY, { recursive: true }).pipe(
    Effect.andThen(fs.writeFile(target, png)),
    Effect.mapError((cause) => new PetSheetError({ stage: "write", detail: target, cause })),
  );
  yield* Console.log(`Wrote ${target} (${png.length} bytes)`);
});

const PLACEHOLDER_COLORS: Record<Species, string> = {
  cat: "#e07b39",
  dog: "#9a6b43",
  "guinea-pig": "#c9a26b",
  rabbit: "#9aa3ad",
  hamster: "#e0a943",
  mouse: "#b8b8c4",
  parrot: "#3fa34d",
  goldfish: "#f08a24",
};

function placeholderEars(pet: Species, color: string) {
  switch (pet) {
    case "cat":
      return `<path d="M18 24 L21 8 L30 19 Z M46 24 L43 8 L34 19 Z" fill="${color}"/>`;
    case "dog":
      return `<ellipse cx="17" cy="28" rx="5" ry="10" fill="#6b4a2e"/><ellipse cx="47" cy="28" rx="5" ry="10" fill="#6b4a2e"/>`;
    case "rabbit":
      return `<ellipse cx="25" cy="11" rx="4" ry="11" fill="${color}"/><ellipse cx="39" cy="11" rx="4" ry="11" fill="${color}"/>`;
    case "mouse":
      return `<circle cx="18" cy="19" r="8" fill="${color}"/><circle cx="46" cy="19" r="8" fill="${color}"/>`;
    case "hamster":
    case "guinea-pig":
      return `<circle cx="21" cy="21" r="4" fill="${color}"/><circle cx="43" cy="21" r="4" fill="${color}"/>`;
    case "parrot":
      return `<path d="M30 12 L32 4 L34 12 Z M34 13 L40 6 L38 14 Z" fill="#d6453d"/><path d="M33 36 l6 2 l-6 3 z" fill="#f2c14e"/>`;
    case "goldfish":
      return `<path d="M48 36 L62 26 L62 46 Z" fill="${color}"/>`;
  }
}

/** A small mark per state, so each row reads differently until real art exists. */
function stateMark(state: number, frame: number) {
  const lift = frame % 2 === 0 ? 0 : -2;
  switch (state) {
    case 1:
      return `<path d="M47 ${6 + lift} h7 l-7 8 h7" stroke="#556" stroke-width="2" fill="none"/>`;
    case 2:
      return `<circle cx="${52 + (frame % 2) * 2}" cy="${30 + lift}" r="4" fill="#fff" stroke="#333"/>`;
    case 3:
      return `<g fill="#333">${[0, 1, 2]
        .map((dot) => `<circle cx="${44 + dot * 6}" cy="10" r="${dot <= frame % 3 ? 2 : 1}"/>`)
        .join("")}</g>`;
    case 4:
      return `<rect x="48" y="44" width="12" height="4" fill="#555" transform="rotate(${frame * 30} 54 46)"/>`;
    case 5:
      return `<circle cx="${49 + frame}" cy="46" r="5" fill="none" stroke="#333" stroke-width="2"/><path d="M${53 + frame} 50 L${57 + frame} 54" stroke="#333" stroke-width="2"/>`;
    case 6:
      return `<rect x="44" y="${4 + lift}" width="18" height="10" rx="4" fill="#fff" stroke="#333"/>`;
    case 7:
      return `<path d="M52 ${13 + lift} l-4 -4 a3 3 0 0 1 4 -3 a3 3 0 0 1 4 3 z" fill="#e0457b"/>`;
    case 8:
      return `<rect x="51" y="${3 + lift}" width="3" height="9" fill="#d6453d"/><rect x="51" y="${14 + lift}" width="3" height="3" fill="#d6453d"/>`;
    default:
      return "";
  }
}

function placeholderFrame(pet: Species, state: number, frame: number) {
  const color = PLACEHOLDER_COLORS[pet];
  const bob = [0, -1, 0, 1][frame]!;
  const eyes =
    state === 9
      ? `<path d="M24 30 l5 5 M29 30 l-5 5 M36 30 l5 5 M41 30 l-5 5" stroke="#222" stroke-width="2"/>`
      : state === 1
        ? `<path d="M24 33 h6 M36 33 h6" stroke="#222" stroke-width="2"/>`
        : `<circle cx="27" cy="33" r="2.5" fill="#222"/><circle cx="39" cy="33" r="2.5" fill="#222"/>`;
  const mouth =
    state === 6 && frame % 2 === 0
      ? `<ellipse cx="33" cy="42" rx="3" ry="2.5" fill="#222"/>`
      : `<path d="M30 41 q3 3 6 0" stroke="#222" stroke-width="1.5" fill="none"/>`;
  const width = pet === "guinea-pig" || pet === "hamster" ? 20 : 17;
  const body =
    pet === "goldfish"
      ? `<ellipse cx="30" cy="36" rx="20" ry="14" fill="${color}"/>`
      : `<ellipse cx="32" cy="38" rx="${width}" ry="17" fill="${color}"/>`;
  return `<g transform="translate(0 ${bob})">${placeholderEars(pet, color)}${body}${eyes}${mouth}</g>${stateMark(state, frame)}`;
}

function placeholderSheetSvg(pet: Species) {
  const frames: Array<string> = [];
  for (let row = 0; row < SHEET_ROWS; row++) {
    for (let column = 0; column < SHEET_COLUMNS; column++) {
      const state = row * 2 + Math.floor(column / FRAMES_PER_STATE);
      const frame = placeholderFrame(pet, state, column % FRAMES_PER_STATE);
      frames.push(
        `<g transform="translate(${column * FRAME_SIZE} ${row * FRAME_SIZE})">${frame}</g>`,
      );
    }
  }
  const width = SHEET_COLUMNS * FRAME_SIZE;
  const height = SHEET_ROWS * FRAME_SIZE;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><rect width="${width}" height="${height}" fill="#ff00ff"/>${frames.join("")}</svg>`;
}

const importCommand = Command.make(
  "import",
  {
    sheet: Argument.String("sheet").pipe(
      Argument.withDescription("Raw sheet PNG with a flat #FF00FF background."),
    ),
    pet: Flag.String("pet").pipe(Flag.withDescription("Pet id; the output is <pet>.png.")),
  },
  ({ sheet, pet }) =>
    Effect.gen(function* () {
      const fs = yield* FileSystem.FileSystem;
      const input = yield* fs
        .readFile(sheet)
        .pipe(
          Effect.mapError((cause) => new PetSheetError({ stage: "read", detail: sheet, cause })),
        );
      yield* writeSheet(pet, yield* optimizeSheet(Buffer.from(input)));
    }),
).pipe(Command.withDescription("Key out magenta, check the 8x5 grid and write the web sheet."));

// Drawn on magenta and run through the same import path, so the placeholders prove it works.
const placeholdersCommand = Command.make("placeholders", {}, () =>
  Effect.forEach(
    BOT_PET_SPECIES,
    (pet) =>
      Effect.tryPromise({
        try: () =>
          sharp(Buffer.from(placeholderSheetSvg(pet)))
            .png()
            .toBuffer(),
        catch: (cause) => new PetSheetError({ stage: "render", detail: pet, cause }),
      }).pipe(
        Effect.flatMap(optimizeSheet),
        Effect.flatMap((png) => writeSheet(pet, png)),
      ),
    { discard: true },
  ),
).pipe(Command.withDescription("Draw simple placeholder sheets for every built-in pet."));

const command = Command.make("bot-pet-sheets").pipe(
  Command.withSubcommands([importCommand, placeholdersCommand]),
);

if (import.meta.main) {
  Command.run(command, { version: "0.0.0" }).pipe(
    Effect.provide(NodeServices.layer),
    NodeRuntime.runMain,
  );
}
