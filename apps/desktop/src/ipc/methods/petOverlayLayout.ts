interface Point {
  readonly x: number;
  readonly y: number;
}

interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

const MIN_SIZE = 56;
const MAX_SIZE = 220;
const EDGE = 12;

const clamp = (value: number, min: number, max: number) =>
  Math.min(Math.max(value, min), Math.max(min, max));

/** The pet's default size on a display: about 6% of the work area's shorter side. */
export function petBaseSize(workArea: Rect): number {
  return clamp(Math.round(0.06 * Math.min(workArea.width, workArea.height)), 72, 160);
}

export function petSize(baseSize: number, scale: number): number {
  return clamp(Math.round(baseSize * scale), MIN_SIZE, MAX_SIZE);
}

/** Bubbles grow a little with a big pet, never below their normal size. */
export const petTextScale = (size: number) => clamp(size / 96, 1, 1.3);

/** The bottom right corner of the work area. */
export function defaultPetAnchor(workArea: Rect, size: number): Point {
  return {
    x: workArea.x + workArea.width - EDGE * 2 - size / 2,
    y: workArea.y + workArea.height - EDGE,
  };
}

/** Keeps the whole pet on the work area; the anchor is its bottom center. */
export function clampPetAnchor(anchor: Point, workArea: Rect, size: number): Point {
  return {
    x: Math.round(clamp(anchor.x, workArea.x + size / 2, workArea.x + workArea.width - size / 2)),
    y: Math.round(clamp(anchor.y, workArea.y + size, workArea.y + workArea.height)),
  };
}

/**
 * The window around the pet: as wide as its widest bubble and tall enough for the pet and one
 * bubble above it, or below it near the top of the screen. Clamped to the work area, so the pet
 * sits off center in it near a side.
 */
export function petWindowLayout(anchor: Point, workArea: Rect, size: number, visiting = false) {
  const text = petTextScale(size);
  const width = Math.min(workArea.width, Math.max(size + 48, Math.round(320 * text)));
  const bubbleArea = Math.round(200 * text);
  const height = size + bubbleArea;
  const below = anchor.y - size - bubbleArea < workArea.y;
  const x = Math.round(
    clamp(anchor.x - width / 2, workArea.x, workArea.x + workArea.width - width),
  );
  const y = Math.round(below ? anchor.y - size : anchor.y - height);
  if (!visiting) {
    return {
      bounds: { x, y, width, height },
      petLeft: Math.round(anchor.x - size / 2 - x),
      below,
      visitFrom: null,
    };
  }
  // A visitor walks in from the nearer side and stands beside the pet, on either side.
  const workRight = workArea.x + workArea.width;
  const visitFrom: "left" | "right" =
    anchor.x - workArea.x <= workRight - anchor.x ? "left" : "right";
  const reach = Math.round(size * 1.5 + 8);
  const left =
    visitFrom === "left" ? workArea.x : Math.max(workArea.x, Math.min(x, anchor.x - reach));
  const right =
    visitFrom === "right" ? workRight : Math.min(workRight, Math.max(x + width, anchor.x + reach));
  return {
    bounds: { x: left, y, width: right - left, height },
    petLeft: Math.round(anchor.x - size / 2 - left),
    below,
    visitFrom,
  };
}
