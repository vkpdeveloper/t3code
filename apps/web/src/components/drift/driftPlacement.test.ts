import { describe, expect, it } from "vite-plus/test";

import { placeText } from "./driftPlacement";

const view = { width: 1600, height: 1000 };
const box = { width: 300, height: 60 };
const margin = 40;

/** A busy screen with one empty block of cells, columns c0..c1 and rows r0..r1. */
function roomWithEmptyBlock(c0: number, c1: number, r0: number, r1: number) {
  const cols = 32;
  const rows = 20;
  const cost = Array.from({ length: cols * rows }, (_, index) => {
    const col = index % cols;
    const row = Math.floor(index / cols);
    return col >= c0 && col <= c1 && row >= r0 && row <= r1 ? 0 : 1;
  });
  return { cols, rows, cost, light: null };
}

describe("placeText", () => {
  it("puts auto text in the empty part of a busy screen", () => {
    // Empty: x 1000..1500, y 700..900 (cells are 50 by 50).
    const spot = placeText({
      position: "auto",
      room: roomWithEmptyBlock(20, 29, 14, 17),
      view,
      box,
      margin,
    });
    expect(spot.x).toBeGreaterThanOrEqual(1000 - 25);
    expect(spot.x + box.width).toBeLessThanOrEqual(1500 + 25);
    expect(spot.y).toBeGreaterThanOrEqual(700 - 25);
    expect(spot.y + box.height).toBeLessThanOrEqual(900 + 25);
  });

  it("keeps a position the user asked for, and centers when nothing was measured", () => {
    const room = roomWithEmptyBlock(20, 29, 14, 17);
    expect(placeText({ position: "top-left", room, view, box, margin })).toEqual({
      x: margin,
      y: margin,
    });
    expect(placeText({ position: "auto", room: null, view, box, margin })).toEqual({
      x: (view.width - box.width) / 2,
      y: (view.height - box.height) / 2,
    });
  });
});
