import type { DriftScreenRoom } from "@t3tools/contracts";

export const ROOM_COLS = 32;
export const ROOM_ROWS = 20;
/** Pixels sampled across each cell in the screen picture. */
export const ROOM_SAMPLES_PER_CELL = 8;
/** Mean brightness change between neighboring pixels that counts as fully busy, such as text. */
const BUSY_CHANGE = 24;
/** Around the pointer is where the user is looking. */
const POINTER_RADIUS = 220;
const POINTER_COST = 2;
/** The front window is what the user works in; with no picture it is all there is to go on. */
const FRONT_WINDOW_COST = 0.25;
const FRONT_WINDOW_COST_BLIND = 1;
const PILL_MARGIN = 12;
const BLOCKED = 100;

interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** A picture of the whole display, 4 bytes a pixel, as `NativeImage.toBitmap` gives it. */
interface ScreenBitmap {
  readonly data: Uint8Array;
  readonly width: number;
  readonly height: number;
}

const overlaps = (cell: Rect, rect: Rect) =>
  cell.x < rect.x + rect.width &&
  rect.x < cell.x + cell.width &&
  cell.y < rect.y + rect.height &&
  rect.y < cell.y + cell.height;

/** Mean brightness change in each cell of `area`, 0 for flat and 1 for busy. */
function detail(bitmap: ScreenBitmap, display: Rect, area: Rect): Array<number> {
  const { data, width, height } = bitmap;
  const luma = new Float32Array(width * height);
  for (let i = 0; i < luma.length; i++) {
    // Either channel order: the weights only need to be close.
    luma[i] = 0.2 * data[i * 4]! + 0.6 * data[i * 4 + 1]! + 0.2 * data[i * 4 + 2]!;
  }
  const sx = width / display.width;
  const sy = height / display.height;
  const cells: Array<number> = [];
  for (let row = 0; row < ROOM_ROWS; row++) {
    for (let col = 0; col < ROOM_COLS; col++) {
      const x0 = Math.floor((area.x - display.x + (col * area.width) / ROOM_COLS) * sx);
      const x1 = Math.floor((area.x - display.x + ((col + 1) * area.width) / ROOM_COLS) * sx);
      const y0 = Math.floor((area.y - display.y + (row * area.height) / ROOM_ROWS) * sy);
      const y1 = Math.floor((area.y - display.y + ((row + 1) * area.height) / ROOM_ROWS) * sy);
      let change = 0;
      let pairs = 0;
      for (let y = Math.max(0, y0); y < Math.min(height - 1, y1); y++) {
        for (let x = Math.max(0, x0); x < Math.min(width - 1, x1); x++) {
          const at = y * width + x;
          change += Math.abs(luma[at + 1]! - luma[at]!) + Math.abs(luma[at + width]! - luma[at]!);
          pairs += 2;
        }
      }
      cells.push(pairs === 0 ? 0 : Math.min(1, change / pairs / BUSY_CHANGE));
    }
  }
  return cells;
}

/**
 * Where Drift's text would cover the least of `area`, the screen window's bounds: busy parts of
 * the screen picture, the front window, around the pointer, and never the pill. Each input is
 * optional, so it still answers with whatever this platform could see.
 */
export function screenRoom(input: {
  readonly area: Rect;
  readonly display: Rect;
  readonly bitmap: ScreenBitmap | null;
  readonly frontWindow: Rect | null;
  readonly pointer: { readonly x: number; readonly y: number };
  readonly pill: Rect | null;
}): DriftScreenRoom {
  const { area } = input;
  const busy = input.bitmap === null ? null : detail(input.bitmap, input.display, area);
  const pill =
    input.pill === null
      ? null
      : {
          x: input.pill.x - PILL_MARGIN,
          y: input.pill.y - PILL_MARGIN,
          width: input.pill.width + 2 * PILL_MARGIN,
          height: input.pill.height + 2 * PILL_MARGIN,
        };
  const cost: Array<number> = [];
  for (let row = 0; row < ROOM_ROWS; row++) {
    for (let col = 0; col < ROOM_COLS; col++) {
      const cell = {
        x: area.x + (col * area.width) / ROOM_COLS,
        y: area.y + (row * area.height) / ROOM_ROWS,
        width: area.width / ROOM_COLS,
        height: area.height / ROOM_ROWS,
      };
      let value = busy?.[row * ROOM_COLS + col] ?? 0;
      if (input.frontWindow !== null && overlaps(cell, input.frontWindow))
        value += busy === null ? FRONT_WINDOW_COST_BLIND : FRONT_WINDOW_COST;
      const dx = cell.x + cell.width / 2 - input.pointer.x;
      const dy = cell.y + cell.height / 2 - input.pointer.y;
      if (dx * dx + dy * dy < POINTER_RADIUS * POINTER_RADIUS) value += POINTER_COST;
      if (pill !== null && overlaps(cell, pill)) value += BLOCKED;
      cost.push(value);
    }
  }
  return { cols: ROOM_COLS, rows: ROOM_ROWS, cost };
}
