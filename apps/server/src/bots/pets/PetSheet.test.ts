import { describe, expect, it } from "@effect/vitest";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Path from "effect/Path";

import * as NodeServices from "@effect/platform-node/NodeServices";
import { BUILT_IN_BOT_PET_BODIES, BUILT_IN_BOT_PET_IDS } from "@t3tools/contracts/botPets";

import {
  assembleSheet,
  cutFrames,
  decodePng,
  keyMagenta,
  layoutStates,
  measureBotPetBody,
  partialPetStates,
  sheetStates,
  type RgbaImage,
} from "./PetSheet.ts";

type Rgb = readonly [number, number, number];
const MAGENTA: Rgb = [255, 0, 255];

const image = (width: number, height: number, paint: (x: number, y: number) => Rgb) => {
  const data = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      data.set([...paint(x, y), 255], (y * width + x) * 4);
    }
  }
  return { width, height, data } satisfies RgbaImage;
};

const pixel = (source: RgbaImage, x: number, y: number) =>
  Array.from(source.data.subarray((y * source.width + x) * 4, (y * source.width + x) * 4 + 4));

/** A grid on magenta; `subject` gives each cell's filled box in cell coordinates, or null. */
const grid = (
  columns: number,
  rows: number,
  cell: number,
  subject: (row: number, column: number) => readonly [number, number, number, number] | null,
) =>
  image(columns * cell, rows * cell, (x, y) => {
    const box = subject(Math.floor(y / cell), Math.floor(x / cell));
    const [left, top, right, bottom] = box ?? [0, 0, 0, 0];
    const cx = x % cell;
    const cy = y % cell;
    return cx >= left && cx < right && cy >= top && cy < bottom ? [240, 240, 240] : MAGENTA;
  });

const lowestOpaqueRow = (frame: RgbaImage) => {
  for (let y = frame.height - 1; y >= 0; y -= 1) {
    for (let x = 0; x < frame.width; x += 1) {
      if (frame.data[(y * frame.width + x) * 4 + 3]! > 128) return y;
    }
  }
  return -1;
};

describe("PetSheet", () => {
  it("keys magenta out with a soft edge in the colour of the fur next to it", () => {
    // Brown fur with a half-blended ring on magenta, and a pink spot well inside it. Unmixing
    // toward channel extremes turned this ring yellow-green.
    const fur: Rgb = [200, 150, 110];
    const keyed = keyMagenta(
      image(13, 13, (x, y) => {
        const ring = Math.max(Math.abs(x - 6), Math.abs(y - 6));
        if (ring === 0) return [230, 150, 180];
        if (ring <= 4) return fur;
        if (ring === 5) return [228, 75, 183];
        return MAGENTA;
      }),
    );
    expect(pixel(keyed, 0, 0)[3]).toBe(0);
    const [r, g, b, alpha] = pixel(keyed, 6, 1);
    expect(alpha).toBeGreaterThan(120);
    expect(alpha).toBeLessThan(136);
    expect([r, g, b].map((value, index) => Math.abs(value! - fur[index]!) <= 4)).toEqual([
      true,
      true,
      true,
    ]);
    expect(pixel(keyed, 6, 6)).toEqual([230, 150, 180, 255]);
  });

  it.effect("rejects art whose frames are empty or cross a cell edge", () =>
    Effect.gen(function* () {
      const empty = yield* Effect.flip(
        cutFrames(
          grid(2, 1, 40, (_, column) => (column === 0 ? [10, 10, 30, 36] : null)),
          { columns: 2, rows: 1 },
        ),
      );
      expect(empty).toMatchObject({ reason: "empty-cell", row: 0, column: 1 });

      const touching = yield* Effect.flip(
        cutFrames(
          grid(2, 1, 40, (_, column) => (column === 0 ? [10, 10, 30, 36] : [10, 10, 40, 36])),
          { columns: 2, rows: 1 },
        ),
      );
      expect(touching).toMatchObject({ reason: "touches-edge", row: 0, column: 1 });
    }),
  );

  it.effect("sizes states cut from different images on one scale per pet", () =>
    Effect.gen(function* () {
      // The same body drawn at twice the resolution in the second image, and a wider state that
      // sets the pet's scale.
      const small = yield* cutFrames(
        grid(2, 2, 40, () => [10, 10, 30, 36]),
        { columns: 2, rows: 2 },
      );
      const large = yield* cutFrames(
        grid(2, 2, 80, () => [20, 20, 60, 72]),
        { columns: 2, rows: 2 },
      );
      const wide = yield* cutFrames(
        grid(2, 2, 40, () => [2, 10, 38, 36]),
        { columns: 2, rows: 2 },
      );
      const [smallFrames, largeFrames, wideFrames] = layoutStates(
        [
          { frames: small, unit: 40 },
          { frames: large, unit: 80 },
          { frames: wide, unit: 40 },
        ],
        64,
      );
      const width = (frame: RgbaImage) => {
        const columns = Array.from({ length: frame.width }, (_, x) =>
          Array.from({ length: frame.height }, (_, y) => pixel(frame, x, y)[3]!).some(
            (alpha) => alpha > 128,
          ),
        );
        return columns.filter(Boolean).length;
      };
      expect(width(largeFrames![0]!)).toBe(width(smallFrames![0]!));
      expect(width(smallFrames![0]!)).toBeLessThan(width(wideFrames![0]!));
      expect(lowestOpaqueRow(largeFrames![0]!)).toBe(lowestOpaqueRow(smallFrames![0]!));
    }),
  );

  it.effect("appends a learned state as the next half row", () =>
    Effect.gen(function* () {
      const solid = (value: number) => image(4, 4, () => [value, value, value]);
      const states = [10, 20, 30].map((value) => Array.from({ length: 4 }, () => solid(value)));
      const sheet = assembleSheet(states, 4);
      expect([sheet.width, sheet.height]).toEqual([32, 8]);
      // State 2 starts row 2; the rest of that row stays empty until another state is learned.
      expect(pixel(sheet, 0, 4)).toEqual([30, 30, 30, 255]);
      expect(pixel(sheet, 16, 4)[3]).toBe(0);

      const read = yield* sheetStates(sheet, 3, 4);
      expect(read.map((frames) => pixel(frames[3]!, 0, 0)[0])).toEqual([10, 20, 30]);
    }),
  );

  it.effect("stands every state on one ground line and keeps a hop inside a state", () =>
    Effect.gen(function* () {
      // State 0 drawn low in its cells; state 1 drawn higher, with its third frame mid-hop.
      const cut = yield* cutFrames(
        grid(8, 1, 40, (_, column) =>
          column < 4 ? [12, 16, 28, 36] : column === 6 ? [12, 2, 28, 14] : [12, 8, 28, 20],
        ),
        { columns: 8, rows: 1 },
      );
      const frames = layoutStates(
        [
          { frames: cut.slice(0, 4), unit: 1 },
          { frames: cut.slice(4), unit: 1 },
        ],
        32,
      ).flat();
      const ground = lowestOpaqueRow(frames[0]!);
      expect(frames.map(lowestOpaqueRow)).toEqual([
        ground,
        ground,
        ground,
        ground,
        ground,
        ground,
        lowestOpaqueRow(frames[6]!),
        ground,
      ]);
      expect(lowestOpaqueRow(frames[6]!)).toBeLessThan(ground);
    }),
  );

  it.effect("shows a state not drawn yet as idle, or as a placeholder before idle", () =>
    Effect.gen(function* () {
      const empty = partialPetStates(new Map(), 32);
      const placeholder = empty.get("idle")!;
      expect(lowestOpaqueRow(placeholder[0]!)).toBeGreaterThan(16);
      expect(empty.get("happy")).toBe(placeholder);

      const cut = (box: readonly [number, number, number, number]) =>
        cutFrames(
          grid(2, 2, 40, () => box),
          { columns: 2, rows: 2 },
        );
      const idle = yield* cut([10, 8, 30, 34]);
      const happy = yield* cut([4, 20, 36, 36]);
      const partial = partialPetStates(
        new Map([
          ["idle", idle],
          ["happy", happy],
        ]),
        32,
      );
      expect(partial.get("sleeping")).toBe(partial.get("idle"));
      expect(partial.get("happy")).not.toBe(partial.get("idle"));
    }),
  );

  it.effect("measures each bundled sheet's body as the shared table records it", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const sheets = path.resolve(import.meta.dirname, "../../../../web/public/bots/pets");
      for (const petId of BUILT_IN_BOT_PET_IDS) {
        const sheet = yield* decodePng(
          yield* fileSystem.readFile(path.join(sheets, `${petId}.png`)),
        );
        expect({ petId, body: yield* measureBotPetBody(sheet) }).toEqual({
          petId,
          body: BUILT_IN_BOT_PET_BODIES[petId],
        });
      }
    }).pipe(Effect.provide(NodeServices.layer)),
  );
});
