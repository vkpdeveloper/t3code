import {
  BOT_PET_BASE_STATES,
  BOT_PET_CELL_SIZE,
  BOT_PET_COLUMNS,
  BOT_PET_FRAMES_PER_STATE,
  botPetStateCell,
  type BotPetBody,
} from "@t3tools/contracts/botPets";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import { PNG } from "pngjs";

/** Straight-alpha RGBA pixels, row-major. */
export interface RgbaImage {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8Array;
}

export class PetSheetInvalidError extends Schema.TaggedError<PetSheetInvalidError>()(
  "PetSheetInvalidError",
  {
    reason: Schema.Literals(["decode", "empty-cell", "touches-edge", "sheet-size"]),
    row: Schema.optionalKey(Schema.Number),
    column: Schema.optionalKey(Schema.Number),
  },
) {
  override get message(): string {
    const cell =
      this.row === undefined ? "" : ` (row ${this.row + 1}, column ${(this.column ?? 0) + 1})`;
    switch (this.reason) {
      case "decode":
        return "The pet art is not a readable PNG.";
      case "empty-cell":
        return `A frame of the pet art is empty${cell}.`;
      case "touches-edge":
        return `A frame of the pet art touches its cell edge${cell}.`;
      case "sheet-size":
        return "The pet sheet does not have the expected size.";
    }
  }
}

const MAGENTA = [255, 0, 255] as const;
// RGB distance below which a pixel is background; generated art adds noise to the flat key.
const BACKGROUND_DISTANCE = 72;
// Pixels this close to the background are an anti-aliased edge and get unmixed from it.
const EDGE_RADIUS = 2;
const OPAQUE_ALPHA = 24;
const MIN_FILLED_FRACTION = 0.004;
// Opaque pixels allowed on a cell's border: a whisker may cross it, a body may not.
const EDGE_TOLERANCE_FRACTION = 0.01;
const CELL_PADDING_FRACTION = 0.05;

const blank = (width: number, height: number): RgbaImage => ({
  width,
  height,
  data: new Uint8Array(width * height * 4),
});

const clampByte = (value: number) => Math.min(255, Math.max(0, Math.round(value)));

// How far an edge pixel looks for the opaque colour it was blended from.
const FOREGROUND_RADIUS = 4;
// Below this distance from magenta a foreground colour cannot tell blend from subject apart.
const MIN_FOREGROUND_CONTRAST = 64;
// How much more magenta than its neighbour an edge pixel may stay, for a pink nose on the rim.
const SPILL_MARGIN = 16;

const magentaDistanceSquared = (data: Uint8Array, offset: number) => {
  const dr = MAGENTA[0] - data[offset]!;
  const dg = data[offset + 1]! - MAGENTA[1];
  const db = MAGENTA[2] - data[offset + 2]!;
  return dr * dr + dg * dg + db * db;
};

/** Green minus the mean of red and blue: magenta lowers it, over-removing magenta raises it. */
const greenExcess = (r: number, g: number, b: number) => g - (r + b) / 2;

/**
 * Keys the flat magenta background out. An edge pixel is a blend of magenta and the opaque colour
 * next to it: alpha is how far along that blend it sits, and its magenta share becomes that
 * colour (unmixing toward channel extremes turns mid-tone fur green). Only pixels next to the
 * background are unmixed, so interior pinks stay opaque.
 */
export const keyMagenta = (image: RgbaImage): RgbaImage => {
  const { width, height, data } = image;
  const background = new Uint8Array(width * height);
  for (let index = 0; index < width * height; index += 1) {
    if (magentaDistanceSquared(data, index * 4) < BACKGROUND_DISTANCE * BACKGROUND_DISTANCE) {
      background[index] = 1;
    }
  }
  const nearBackground = (x: number, y: number) => {
    for (let dy = -EDGE_RADIUS; dy <= EDGE_RADIUS; dy += 1) {
      const row = y + dy;
      if (row < 0 || row >= height) continue;
      for (let dx = -EDGE_RADIUS; dx <= EDGE_RADIUS; dx += 1) {
        const column = x + dx;
        if (column >= 0 && column < width && background[row * width + column] === 1) return true;
      }
    }
    return false;
  };
  const edge = new Uint8Array(width * height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if (background[y * width + x] === 0 && nearBackground(x, y)) edge[y * width + x] = 1;
    }
  }
  /**
   * The mean opaque colour around an edge pixel; a thin tail or whisker has no opaque interior,
   * so it falls back to the nearby pixel least like magenta.
   */
  const foreground = (x: number, y: number): readonly [number, number, number] => {
    let r = 0;
    let g = 0;
    let b = 0;
    let count = 0;
    let farthest = (y * width + x) * 4;
    let farthestDistance = -1;
    for (let row = Math.max(0, y - FOREGROUND_RADIUS); row <= y + FOREGROUND_RADIUS; row += 1) {
      if (row >= height) break;
      for (
        let column = Math.max(0, x - FOREGROUND_RADIUS);
        column <= Math.min(width - 1, x + FOREGROUND_RADIUS);
        column += 1
      ) {
        const index = row * width + column;
        if (background[index] === 1) continue;
        const offset = index * 4;
        if (edge[index] === 0) {
          r += data[offset]!;
          g += data[offset + 1]!;
          b += data[offset + 2]!;
          count += 1;
        } else if (count === 0) {
          const distance = magentaDistanceSquared(data, offset);
          if (distance > farthestDistance) {
            farthestDistance = distance;
            farthest = offset;
          }
        }
      }
    }
    return count > 0
      ? [r / count, g / count, b / count]
      : [data[farthest]!, data[farthest + 1]!, data[farthest + 2]!];
  };
  const out = new Uint8Array(data.length);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const index = y * width + x;
      const offset = index * 4;
      if (background[index] === 1) continue;
      const r = data[offset]!;
      const g = data[offset + 1]!;
      const b = data[offset + 2]!;
      if (edge[index] === 0) {
        out.set([r, g, b, data[offset + 3]!], offset);
        continue;
      }
      const [fr, fg, fb] = foreground(x, y);
      // The smallest alpha any blend with magenta allows; a dark outline is at least this opaque.
      const minimum = Math.max(g / 255, 1 - r / 255, 1 - b / 255);
      const kr = fr - MAGENTA[0];
      const kg = fg - MAGENTA[1];
      const kb = fb - MAGENTA[2];
      const contrast = kr * kr + kg * kg + kb * kb;
      const along =
        contrast < MIN_FOREGROUND_CONTRAST * MIN_FOREGROUND_CONTRAST
          ? 0
          : ((r - MAGENTA[0]) * kr + (g - MAGENTA[1]) * kg + (b - MAGENTA[2]) * kb) / contrast;
      const alpha = Math.min(1, Math.max(minimum, along));
      const sourceAlpha = data[offset + 3]! / 255;
      if (alpha * sourceAlpha < 0.04) continue;
      const red = clampByte(r + (1 - alpha) * kr);
      const blue = clampByte(b + (1 - alpha) * kb);
      // Despill: an edge pixel keeps the green-magenta balance of the colour next to it, within a
      // margin, so neither leftover magenta nor an over-correction to green tints the rim.
      const balance = greenExcess(fr, fg, fb);
      const green = clampByte(
        Math.min(
          Math.max(g + (1 - alpha) * kg, (red + blue) / 2 + balance - SPILL_MARGIN),
          (red + blue) / 2 + Math.max(greenExcess(r, g, b), balance),
        ),
      );
      out.set([red, green, blue, Math.round(alpha * sourceAlpha * 255)], offset);
    }
  }
  return { width, height, data: out };
};

interface Box {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

const cellBounds = (
  image: RgbaImage,
  columns: number,
  rows: number,
  row: number,
  column: number,
) => {
  const left = Math.round((column * image.width) / columns);
  const top = Math.round((row * image.height) / rows);
  return {
    left,
    top,
    width: Math.round(((column + 1) * image.width) / columns) - left,
    height: Math.round(((row + 1) * image.height) / rows) - top,
  };
};

/**
 * Bounding box of a frame's opaque content, how many pixels are opaque, and how many of those sit
 * on its outermost rows and columns.
 */
const contentBox = (frame: RgbaImage) => {
  let left = frame.width;
  let top = frame.height;
  let right = -1;
  let bottom = -1;
  let filled = 0;
  let onBorder = 0;
  for (let y = 0; y < frame.height; y += 1) {
    for (let x = 0; x < frame.width; x += 1) {
      const alpha = frame.data[(y * frame.width + x) * 4 + 3]!;
      if (alpha < OPAQUE_ALPHA) continue;
      filled += 1;
      if (x === 0 || y === 0 || x === frame.width - 1 || y === frame.height - 1) onBorder += 1;
      left = Math.min(left, x);
      top = Math.min(top, y);
      right = Math.max(right, x + 1);
      bottom = Math.max(bottom, y + 1);
    }
  }
  return { box: right < 0 ? null : { left, top, right, bottom }, filled, onBorder };
};

const LANCZOS_LOBES = 3;
const sinc = (x: number) => (x === 0 ? 1 : Math.sin(Math.PI * x) / (Math.PI * x));
const lanczos = (x: number) =>
  Math.abs(x) < LANCZOS_LOBES ? sinc(x) * sinc(x / LANCZOS_LOBES) : 0;

/**
 * Normalised Lanczos-3 taps mapping `length` target pixels onto `[start, start + sourceLength)`.
 * Shrinking widens the kernel so every source pixel counts; taps stay inside `[min, max)`, the
 * source cell, so a neighbouring frame never bleeds in.
 */
const lanczosTaps = (
  start: number,
  sourceLength: number,
  length: number,
  min: number,
  max: number,
) => {
  const ratio = sourceLength / length;
  const stretch = Math.max(1, ratio);
  return Array.from({ length }, (_, target) => {
    const center = start + (target + 0.5) * ratio;
    const taps: Array<readonly [number, number]> = [];
    let total = 0;
    const from = Math.max(min, Math.floor(center - LANCZOS_LOBES * stretch));
    const to = Math.min(max, Math.ceil(center + LANCZOS_LOBES * stretch));
    for (let source = from; source < to; source += 1) {
      const weight = lanczos((source + 0.5 - center) / stretch);
      if (weight === 0) continue;
      taps.push([source, weight]);
      total += weight;
    }
    return taps.map(([source, weight]) => [source, weight / total] as const);
  });
};

/**
 * Lanczos-3 resample of `region` of `image` to `width` x `height`, in premultiplied alpha so
 * transparent pixels add no colour fringe. Reads only pixels inside `clip`.
 */
const resample = (
  image: RgbaImage,
  region: Box,
  width: number,
  height: number,
  clip: Box,
): RgbaImage => {
  const xTaps = lanczosTaps(region.left, region.right - region.left, width, clip.left, clip.right);
  const yTaps = lanczosTaps(region.top, region.bottom - region.top, height, clip.top, clip.bottom);
  // Horizontal pass over every source row of the clip, premultiplied.
  const rows = clip.bottom - clip.top;
  const horizontal = new Float64Array(rows * width * 4);
  for (let row = 0; row < rows; row += 1) {
    const sourceRow = (clip.top + row) * image.width;
    for (let x = 0; x < width; x += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (const [source, weight] of xTaps[x]!) {
        const offset = (sourceRow + source) * 4;
        const alpha = (image.data[offset + 3]! / 255) * weight;
        r += image.data[offset]! * alpha;
        g += image.data[offset + 1]! * alpha;
        b += image.data[offset + 2]! * alpha;
        a += alpha;
      }
      horizontal.set([r, g, b, a], (row * width + x) * 4);
    }
  }
  const out = blank(width, height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (const [source, weight] of yTaps[y]!) {
        const offset = ((source - clip.top) * width + x) * 4;
        r += horizontal[offset]! * weight;
        g += horizontal[offset + 1]! * weight;
        b += horizontal[offset + 2]! * weight;
        a += horizontal[offset + 3]! * weight;
      }
      const offset = (y * width + x) * 4;
      // Lanczos rings past the edge of the art; clamp the alpha it overshoots or undershoots.
      const alpha = Math.min(1, Math.max(0, a));
      if (alpha > 0) {
        out.data[offset] = clampByte(r / a);
        out.data[offset + 1] = clampByte(g / a);
        out.data[offset + 2] = clampByte(b / a);
      }
      out.data[offset + 3] = clampByte(alpha * 255);
    }
  }
  return out;
};

const blit = (target: RgbaImage, source: RgbaImage, left: number, top: number) => {
  for (let y = 0; y < source.height; y += 1) {
    const from = y * source.width * 4;
    target.data.set(
      source.data.subarray(from, from + source.width * 4),
      ((top + y) * target.width + left) * 4,
    );
  }
};

const unionBox = (boxes: ReadonlyArray<Box>) =>
  boxes.reduce<Box>(
    (acc, box) => ({
      left: Math.min(acc.left, box.left),
      top: Math.min(acc.top, box.top),
      right: Math.max(acc.right, box.right),
      bottom: Math.max(acc.bottom, box.bottom),
    }),
    boxes[0]!,
  );

/** Copies `bounds` of `image` into its own image. */
const crop = (
  image: RgbaImage,
  bounds: { left: number; top: number; width: number; height: number },
): RgbaImage => {
  const out = blank(bounds.width, bounds.height);
  for (let y = 0; y < bounds.height; y += 1) {
    const from = ((bounds.top + y) * image.width + bounds.left) * 4;
    out.data.set(image.data.subarray(from, from + bounds.width * 4), y * bounds.width * 4);
  }
  return out;
};

/**
 * Keys art on magenta and cuts its `columns` x `rows` grid into frames, in reading order. Fails
 * on an empty frame or one whose body crosses its cell edge.
 */
export const cutFrames = Effect.fn("PetSheet.cutFrames")(function* (
  raw: RgbaImage,
  grid: { readonly columns: number; readonly rows: number },
) {
  const keyed = keyMagenta(raw);
  const frames: Array<RgbaImage> = [];
  for (let row = 0; row < grid.rows; row += 1) {
    for (let column = 0; column < grid.columns; column += 1) {
      const frame = crop(keyed, cellBounds(keyed, grid.columns, grid.rows, row, column));
      const { box, filled, onBorder } = contentBox(frame);
      if (box === null || filled < frame.width * frame.height * MIN_FILLED_FRACTION) {
        return yield* new PetSheetInvalidError({ reason: "empty-cell", row, column });
      }
      const perimeter = 2 * (frame.width + frame.height);
      if (onBorder > Math.max(2, perimeter * EDGE_TOLERANCE_FRACTION)) {
        return yield* new PetSheetInvalidError({ reason: "touches-edge", row, column });
      }
      frames.push(frame);
    }
  }
  return frames;
});

/**
 * A state's frames, and how many of their pixels make one unit of the pet's size. States cut
 * from different images share a unit only when they draw the pet at the same size per unit.
 */
export interface StateFrames {
  readonly frames: ReadonlyArray<RgbaImage>;
  readonly unit: number;
}

/**
 * Places states on `cellSize` frames at one scale for the whole pet, so no state resizes it: the
 * largest state fills the cell. Each state's frames share one placement, centred on a common
 * ground line, since art draws states at different heights; a hop inside a state still rises.
 */
export const layoutStates = (
  states: ReadonlyArray<StateFrames>,
  cellSize: number = BOT_PET_CELL_SIZE,
): Array<Array<RgbaImage>> => {
  const placed = states.map(({ frames, unit }) => {
    const boxes = frames.flatMap((frame) => contentBox(frame).box ?? []);
    return { frames, unit, union: boxes.length === 0 ? null : unionBox(boxes) };
  });
  const padding = Math.round(cellSize * CELL_PADDING_FRACTION);
  const inner = cellSize - padding * 2;
  // Output pixels per unit.
  const scale = Math.min(
    ...placed.flatMap(({ unit, union }) =>
      union === null
        ? []
        : [
            (inner * unit) / (union.right - union.left),
            (inner * unit) / (union.bottom - union.top),
          ],
    ),
  );
  return placed.map(({ frames, unit, union }) =>
    frames.map((source) => {
      const frame = blank(cellSize, cellSize);
      if (union === null) return frame;
      const width = Math.max(1, Math.round(((union.right - union.left) * scale) / unit));
      const height = Math.max(1, Math.round(((union.bottom - union.top) * scale) / unit));
      const whole = { left: 0, top: 0, right: source.width, bottom: source.height };
      const scaled = resample(source, union, width, height, whole);
      blit(frame, scaled, Math.floor((cellSize - width) / 2), cellSize - padding - height);
      return frame;
    }),
  );
};

// A soft grey shape where a pet will stand, for a pet whose idle frames are not drawn yet.
const PLACEHOLDER_RGB = [148, 163, 184] as const;
const PLACEHOLDER_ALPHA = 0.6;

const placeholderFrame = (cellSize: number): RgbaImage => {
  const frame = blank(cellSize, cellSize);
  const padding = Math.round(cellSize * CELL_PADDING_FRACTION);
  const rx = cellSize * 0.3;
  const ry = cellSize * 0.26;
  const cx = cellSize / 2;
  const cy = cellSize - padding - ry;
  for (let y = 0; y < cellSize; y += 1) {
    for (let x = 0; x < cellSize; x += 1) {
      const dx = (x + 0.5 - cx) / rx;
      const dy = (y + 0.5 - cy) / ry;
      // About one pixel of soft edge, so the shape is not jagged.
      const coverage = Math.min(1, Math.max(0, (1 - Math.sqrt(dx * dx + dy * dy)) * ry));
      if (coverage === 0) continue;
      frame.data.set(
        [...PLACEHOLDER_RGB, clampByte(coverage * PLACEHOLDER_ALPHA * 255)],
        (y * cellSize + x) * 4,
      );
    }
  }
  return frame;
};

/**
 * Every base state of a pet that is still being drawn, laid out at one scale like a whole pet.
 * A state not drawn yet shows the idle frames, or a placeholder until idle is drawn.
 */
export const partialPetStates = (
  drawn: ReadonlyMap<string, ReadonlyArray<RgbaImage>>,
  cellSize: number = BOT_PET_CELL_SIZE,
): ReadonlyMap<string, ReadonlyArray<RgbaImage>> => {
  const present = BOT_PET_BASE_STATES.filter((state) => drawn.has(state));
  // Each image draws the pet at the same share of its cells.
  const laid = layoutStates(
    present.map((state) => {
      const frames = drawn.get(state)!;
      return { frames, unit: frames[0]!.width };
    }),
    cellSize,
  );
  const byState = new Map(present.map((state, index) => [state, laid[index]!]));
  const fallback =
    byState.get("idle") ??
    Array.from({ length: BOT_PET_FRAMES_PER_STATE }, () => placeholderFrame(cellSize));
  return new Map(BOT_PET_BASE_STATES.map((state) => [state, byState.get(state) ?? fallback]));
};

/** The side of a square with the frame's opaque area, a size that does not depend on pose. */
export const bodySize = (frame: RgbaImage) => {
  let area = 0;
  for (let offset = 3; offset < frame.data.length; offset += 4) area += frame.data[offset]! / 255;
  return Math.sqrt(area);
};

/** Resamples a whole image to `width` x `height`. */
export const resizeImage = (image: RgbaImage, width: number, height: number) => {
  const whole = { left: 0, top: 0, right: image.width, bottom: image.height };
  return resample(image, whole, width, height, whole);
};

/** Lays out states of `BOT_PET_FRAMES_PER_STATE` frames each into a pet sheet, two per row. */
export const assembleSheet = (
  states: ReadonlyArray<ReadonlyArray<RgbaImage>>,
  cellSize = states[0]?.[0]?.width ?? BOT_PET_CELL_SIZE,
): RgbaImage => {
  const sheet = blank(BOT_PET_COLUMNS * cellSize, Math.ceil(states.length / 2) * cellSize);
  states.forEach((frames, stateIndex) => {
    const { row, column } = botPetStateCell(stateIndex);
    frames.forEach((frame, frameIndex) => {
      blit(sheet, frame, (column + frameIndex) * cellSize, row * cellSize);
    });
  });
  return sheet;
};

/**
 * Reads `stateCount` states back out of a sheet made by `assembleSheet`. The cell size comes from
 * the sheet's width, since sheets made before full-resolution art have smaller cells.
 */
export const sheetStates = (
  sheet: RgbaImage,
  stateCount: number,
  cellSize = sheet.width / BOT_PET_COLUMNS,
): Effect.Effect<ReadonlyArray<ReadonlyArray<RgbaImage>>, PetSheetInvalidError> =>
  !Number.isInteger(cellSize) ||
  sheet.width !== BOT_PET_COLUMNS * cellSize ||
  sheet.height < Math.ceil(stateCount / 2) * cellSize
    ? Effect.fail(new PetSheetInvalidError({ reason: "sheet-size" }))
    : Effect.succeed(
        Array.from({ length: stateCount }, (_, stateIndex) => {
          const { row, column } = botPetStateCell(stateIndex);
          return Array.from({ length: BOT_PET_FRAMES_PER_STATE }, (_, frameIndex) =>
            crop(sheet, {
              left: (column + frameIndex) * cellSize,
              top: row * cellSize,
              width: cellSize,
              height: cellSize,
            }),
          );
        }),
      );

/** A sheet's body: its idle frames' bounds and mean area, and the bounds of every base state. */
export const measureBotPetBody = (
  sheet: RgbaImage,
  cellSize = sheet.width / BOT_PET_COLUMNS,
): Effect.Effect<BotPetBody, PetSheetInvalidError> =>
  // A sheet drawn before the newest base states has no rows for them.
  sheetStates(
    sheet,
    Math.min(BOT_PET_BASE_STATES.length, Math.floor(sheet.height / cellSize) * 2),
    cellSize,
  ).pipe(
    Effect.flatMap((states) => {
      const measured = states.map((frames) => frames.map(contentBox));
      const idle = measured[0] ?? [];
      const restBoxes = idle.flatMap(({ box }) => (box === null ? [] : [box]));
      const reachBoxes = measured.flat().flatMap(({ box }) => (box === null ? [] : [box]));
      if (restBoxes.length === 0)
        return Effect.fail(new PetSheetInvalidError({ reason: "empty-cell" }));
      const bounds = (boxes: typeof restBoxes) => ({
        left: Math.min(...boxes.map((box) => box.left)),
        top: Math.min(...boxes.map((box) => box.top)),
        right: Math.max(...boxes.map((box) => box.right)),
        bottom: Math.max(...boxes.map((box) => box.bottom)),
      });
      return Effect.succeed({
        cell: cellSize,
        rest: {
          ...bounds(restBoxes),
          area: Math.round(idle.reduce((total, { filled }) => total + filled, 0) / idle.length),
        },
        reach: bounds(reachBoxes),
      });
    }),
  );

/** Flattens transparent art onto magenta, the form the image model is asked to draw. */
export const onMagenta = (image: RgbaImage): RgbaImage => {
  const out = blank(image.width, image.height);
  for (let offset = 0; offset < image.data.length; offset += 4) {
    const alpha = image.data[offset + 3]! / 255;
    out.data[offset] = Math.round(image.data[offset]! * alpha + MAGENTA[0] * (1 - alpha));
    out.data[offset + 1] = Math.round(image.data[offset + 1]! * alpha + MAGENTA[1] * (1 - alpha));
    out.data[offset + 2] = Math.round(image.data[offset + 2]! * alpha + MAGENTA[2] * (1 - alpha));
    out.data[offset + 3] = 255;
  }
  return out;
};

export const decodePng = (bytes: Uint8Array): Effect.Effect<RgbaImage, PetSheetInvalidError> =>
  Effect.try({
    try: () => {
      const png = PNG.sync.read(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
      return { width: png.width, height: png.height, data: new Uint8Array(png.data) };
    },
    catch: () => new PetSheetInvalidError({ reason: "decode" }),
  });

export const encodePng = (image: RgbaImage): Uint8Array => {
  const png = new PNG({ width: image.width, height: image.height });
  png.data = Buffer.from(image.data.buffer, image.data.byteOffset, image.data.byteLength);
  return new Uint8Array(PNG.sync.write(png, { deflateLevel: 9 }));
};
