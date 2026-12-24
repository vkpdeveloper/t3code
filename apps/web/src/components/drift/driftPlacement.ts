import type { DriftScreen } from "@t3tools/contracts/drift";
import type { DriftScreenRoom } from "@t3tools/contracts/ipc";

interface Size {
  readonly width: number;
  readonly height: number;
}

interface Spot {
  readonly x: number;
  readonly y: number;
}

// Among equally empty places, nearer the middle of the screen reads best.
const CENTER_PULL = 0.1;

/** The cells whose centers fall inside `rect`, or at least the one under its middle. */
function coveredCells(room: DriftScreenRoom, view: Size, rect: Spot & Size) {
  const cellWidth = view.width / room.cols;
  const cellHeight = view.height / room.rows;
  let col0 = Math.ceil(rect.x / cellWidth - 0.5);
  let col1 = Math.floor((rect.x + rect.width) / cellWidth - 0.5);
  let row0 = Math.ceil(rect.y / cellHeight - 0.5);
  let row1 = Math.floor((rect.y + rect.height) / cellHeight - 0.5);
  if (col1 < col0) col0 = col1 = Math.floor((rect.x + rect.width / 2) / cellWidth);
  if (row1 < row0) row0 = row1 = Math.floor((rect.y + rect.height / 2) / cellHeight);
  return {
    col0: Math.max(0, col0),
    col1: Math.min(room.cols - 1, col1),
    row0: Math.max(0, row0),
    row1: Math.min(room.rows - 1, row1),
  };
}

/** How light the screen is under `rect`, 0 to 1, or null when the screen could not be seen. */
export function brightnessUnder(
  room: DriftScreenRoom | null,
  view: Size,
  rect: Spot & Size,
): number | null {
  if (room?.light == null) return null;
  const { col0, col1, row0, row1 } = coveredCells(room, view, rect);
  let total = 0;
  for (let row = row0; row <= row1; row++) {
    for (let col = col0; col <= col1; col++) total += room.light[row * room.cols + col] ?? 0;
  }
  return total / ((col1 - col0 + 1) * (row1 - row0 + 1));
}

/** The top-left corner for an explicit `position`, `margin` in from the edges. */
function anchored(position: DriftScreen["position"], view: Size, box: Size, margin: number): Spot {
  const left = margin;
  const right = view.width - margin - box.width;
  const top = margin;
  const bottom = view.height - margin - box.height;
  const x = position.endsWith("left")
    ? left
    : position.endsWith("right")
      ? right
      : (view.width - box.width) / 2;
  const y = position.startsWith("top")
    ? top
    : position.startsWith("bottom")
      ? bottom
      : (view.height - box.height) / 2;
  return { x, y };
}

/**
 * Where a `box` of text goes in a `view` the size of Drift's screen window: where the user asked,
 * or for `auto` the place whose cells of `room` cost the least on average. Cells count when their
 * centers fall inside the box. With no room measured, it goes in the middle.
 */
export function placeText(input: {
  readonly position: DriftScreen["position"];
  readonly room: DriftScreenRoom | null;
  readonly view: Size;
  readonly box: Size;
  readonly margin: number;
}): Spot {
  const { room, view, box, margin } = input;
  if (input.position !== "auto" || room === null) {
    return anchored(input.position === "auto" ? "center" : input.position, view, box, margin);
  }
  const cellWidth = view.width / room.cols;
  const cellHeight = view.height / room.rows;
  // Running sums, so each candidate box costs four lookups.
  const sums = new Float64Array((room.cols + 1) * (room.rows + 1));
  const at = (col: number, row: number) => row * (room.cols + 1) + col;
  for (let row = 0; row < room.rows; row++) {
    for (let col = 0; col < room.cols; col++) {
      sums[at(col + 1, row + 1)] =
        (room.cost[row * room.cols + col] ?? 0) +
        sums[at(col, row + 1)]! +
        sums[at(col + 1, row)]! -
        sums[at(col, row)]!;
    }
  }
  const maxX = Math.max(margin, view.width - margin - box.width);
  const maxY = Math.max(margin, view.height - margin - box.height);
  const stepX = cellWidth / 2;
  const stepY = cellHeight / 2;
  let best = anchored("center", view, box, margin);
  let bestCost = Number.POSITIVE_INFINITY;
  for (let y = margin; y <= maxY + 0.5; y += stepY) {
    for (let x = margin; x <= maxX + 0.5; x += stepX) {
      const left = Math.min(x, maxX);
      const top = Math.min(y, maxY);
      const { col0, col1, row0, row1 } = coveredCells(room, view, { x: left, y: top, ...box });
      const cells = (col1 - col0 + 1) * (row1 - row0 + 1);
      const total =
        sums[at(col1 + 1, row1 + 1)]! -
        sums[at(col0, row1 + 1)]! -
        sums[at(col1 + 1, row0)]! +
        sums[at(col0, row0)]!;
      const dx = (left + box.width / 2 - view.width / 2) / view.width;
      const dy = (top + box.height / 2 - view.height / 2) / view.height;
      const cost = total / cells + CENTER_PULL * Math.hypot(dx, dy);
      if (cost < bestCost) {
        bestCost = cost;
        best = { x: left, y: top };
      }
    }
  }
  return best;
}
