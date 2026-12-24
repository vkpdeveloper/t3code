import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import {
  BOT_PET_BASE_STATES,
  BUILT_IN_BOT_PET_IDS,
  BUILT_IN_BOT_PET_SHEET_STATES,
} from "@t3tools/contracts/botPets";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";

import {
  assembleSheet,
  bodySize,
  decodePng,
  encodePng,
  sheetStates,
  type RgbaImage,
} from "../src/bots/pets/PetSheet.ts";
import { processPetSheets } from "./process-pet-sheets.ts";

type Rgba = readonly [number, number, number, number];
type Box = readonly [left: number, top: number, right: number, bottom: number];

const fill = (size: number, box: Box, color: Rgba, background: Rgba): RgbaImage => {
  const data = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const inside = x >= box[0] && x < box[2] && y >= box[1] && y < box[3];
      data.set(inside ? color : background, (y * size + x) * 4);
    }
  }
  return { width: size, height: size, data };
};

/** State art as the owner draws it: a 2 x 2 grid of `cell` frames on magenta. */
const stateArt = (cell: number, box: Box, color: Rgba) => {
  const frame = fill(cell, box, color, [255, 0, 255, 255]);
  const image = { width: cell * 2, height: cell * 2, data: new Uint8Array(cell * cell * 16) };
  for (let y = 0; y < cell * 2; y += 1) {
    for (let x = 0; x < cell * 2; x += 1) {
      const from = ((y % cell) * cell + (x % cell)) * 4;
      image.data.set(frame.data.subarray(from, from + 4), (y * cell * 2 + x) * 4);
    }
  }
  return encodePng(image);
};

/** The mean colour of a frame's opaque pixels. */
const meanColor = (frame: RgbaImage) => {
  const sum = [0, 0, 0];
  let count = 0;
  for (let offset = 0; offset < frame.data.length; offset += 4) {
    if (frame.data[offset + 3]! < 250) continue;
    for (let channel = 0; channel < 3; channel += 1) sum[channel]! += frame.data[offset + channel]!;
    count += 1;
  }
  return sum.map((total) => Math.round(total / count));
};

describe("process-pet-sheets", () => {
  it.effect("splices redrawn states over a pet's sheet at the size of its idle", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const root = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-pet-sheets-" });
      const sheets = path.join(root, "sheets");
      const art = path.join(root, "art");
      const review = path.join(root, "review");
      yield* fileSystem.makeDirectory(sheets);
      yield* fileSystem.makeDirectory(path.join(art, "cat"), { recursive: true });

      // Every current state draws the same body in its own colour.
      const current = encodePng(
        assembleSheet(
          BOT_PET_BASE_STATES.map((_, index) =>
            Array.from({ length: 4 }, () =>
              fill(32, [10, 12, 22, 30], [index * 20, 100, 100, 255], [0, 0, 0, 0]),
            ),
          ),
        ),
      );
      for (const petId of BUILT_IN_BOT_PET_IDS) {
        yield* fileSystem.writeFile(path.join(sheets, `${petId}.png`), current);
      }
      // New idle and happy draw the body larger in their cells; oops crosses its cell edge.
      yield* fileSystem.writeFile(
        path.join(art, "cat", "idle.png"),
        stateArt(64, [16, 16, 48, 60], [250, 200, 0, 255]),
      );
      yield* fileSystem.writeFile(
        path.join(art, "cat", "happy.png"),
        stateArt(64, [16, 16, 48, 60], [0, 200, 250, 255]),
      );
      yield* fileSystem.writeFile(
        path.join(art, "cat", "oops.png"),
        stateArt(64, [0, 16, 48, 60], [0, 200, 250, 255]),
      );

      const failure = yield* Effect.flip(
        processPetSheets({ art: Option.some(art), sheets, cellSize: 32, review }),
      );
      expect(failure).toMatchObject({ _tag: "PetSheetsFailedError", failed: 1 });

      const cat = yield* decodePng(yield* fileSystem.readFile(path.join(sheets, "cat.png")));
      // Two states to a row, the walk after the base states.
      expect([cat.width, cat.height]).toEqual([
        8 * 32,
        Math.ceil(BUILT_IN_BOT_PET_SHEET_STATES.length / 2) * 32,
      ]);
      const states = yield* sheetStates(cat, BOT_PET_BASE_STATES.length);
      const color = (state: (typeof BOT_PET_BASE_STATES)[number]) =>
        meanColor(states[BOT_PET_BASE_STATES.indexOf(state)]![0]!);
      expect(color("idle")).toEqual([250, 200, 0]);
      expect(color("happy")).toEqual([0, 200, 250]);
      expect(color("sleeping")).toEqual([20, 100, 100]);
      expect(color("oops")).toEqual([180, 100, 100]);
      // A state kept from the old sheet is resized with the pet, so it matches the new idle.
      const idleSize = bodySize(states[0]![0]!);
      expect(Math.abs(bodySize(states[1]![0]!) / idleSize - 1)).toBeLessThan(0.05);

      // Pets without new art keep their sheet; redrawn states get review images.
      expect(new Uint8Array(yield* fileSystem.readFile(path.join(sheets, "dog.png")))).toEqual(
        current,
      );
      expect((yield* fileSystem.readDirectory(review)).toSorted()).toEqual([
        "cat-happy.png",
        "cat-idle.png",
        "cat.png",
      ]);
    }).pipe(Effect.scoped, Effect.provide(NodeServices.layer)),
  );
});
