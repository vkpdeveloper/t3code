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

/** What the page shows beside the pet, such as a bubble; zero when only the pet shows. */
export interface PetRoom {
  readonly width: number;
  readonly height: number;
}

export const NO_ROOM: PetRoom = { width: 0, height: 0 };

const BUBBLE_GAP = 6;

/**
 * The window around the pet: just the pet and the badges on its shoulders, plus room for a bubble
 * while one shows, above the pet or below it near the top of the screen. Clamped to the work
 * area, so the pet sits off center in it near a side. While a visitor is on, it reaches the screen
 * edge the visitor walks in from, on the side with room for it to stand.
 */
export function petWindowLayout(
  anchor: Point,
  workArea: Rect,
  size: number,
  room: PetRoom = NO_ROOM,
  visiting = false,
) {
  const pad = Math.round(10 * petTextScale(size));
  const bubble = room.height > 0 ? room.height + BUBBLE_GAP : 0;
  const width = Math.min(workArea.width, Math.max(size + 2 * pad, room.width));
  const below = anchor.y - size - Math.max(pad, bubble) < workArea.y;
  const height = size + (below ? pad + bubble : Math.max(pad, bubble));
  const x = Math.round(
    clamp(anchor.x - width / 2, workArea.x, workArea.x + workArea.width - width),
  );
  const y = Math.round(below ? anchor.y - size - pad : anchor.y - height);
  const visitFrom = visiting ? visitSide(anchor, workArea, size) : null;
  const left = visitFrom === "left" ? workArea.x : x;
  const right = visitFrom === "right" ? workArea.x + workArea.width : x + width;
  return {
    bounds: { x: left, y, width: right - left, height },
    petLeft: Math.round(anchor.x - size / 2 - left),
    petTop: Math.round(anchor.y - size - y),
    below,
    visitFrom,
  };
}

/** A visitor comes from the nearer screen edge, unless the pet is too close to it to stand by. */
function visitSide(anchor: Point, workArea: Rect, size: number): "left" | "right" {
  const reach = Math.round(size * 1.5 + 8);
  const toLeft = anchor.x - workArea.x;
  const toRight = workArea.x + workArea.width - anchor.x;
  const nearer = toLeft <= toRight ? "left" : "right";
  if ((nearer === "left" ? toLeft : toRight) >= reach) return nearer;
  return nearer === "left" ? "right" : "left";
}

function union(a: Rect, b: Rect): Rect {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return {
    x,
    y,
    width: Math.max(a.x + a.width, b.x + b.width) - x,
    height: Math.max(a.y + a.height, b.y + b.height) - y,
  };
}

/**
 * The window for the pet at `anchor` that also covers it at `trail`, the other end of a stroll,
 * so the pet glides between the two inside the window. The pet's spot is from the top left.
 */
export function petWindowSpan(
  anchor: Point,
  trail: Point | null,
  workArea: Rect,
  size: number,
  room: PetRoom = NO_ROOM,
  visiting = false,
) {
  const here = petWindowLayout(anchor, workArea, size, room, visiting);
  const there = trail === null ? null : petWindowLayout(trail, workArea, size, room, visiting);
  const bounds = there === null ? here.bounds : union(here.bounds, there.bounds);
  return {
    bounds,
    petLeft: Math.round(anchor.x - size / 2 - bounds.x),
    petTop: Math.round(anchor.y - size - bounds.y),
    below: here.below,
    visitFrom: here.visitFrom,
  };
}

/**
 * Which window edge stays put going from `before` to `after`. The page places the pet from that
 * edge, so the pet holds still on screen whether the window or the page updates first.
 */
export function petWindowPin(before: Rect | null, after: Rect) {
  const right = (rect: Rect) => rect.x + rect.width;
  const bottom = (rect: Rect) => rect.y + rect.height;
  const x: "left" | "right" | "center" =
    before === null || before.x === after.x
      ? "left"
      : right(before) === right(after)
        ? "right"
        : Math.abs(before.x + before.width / 2 - (after.x + after.width / 2)) < 1
          ? "center"
          : "left";
  const y: "top" | "bottom" =
    before === null || before.y === after.y || bottom(before) !== bottom(after) ? "top" : "bottom";
  return { x, y };
}
