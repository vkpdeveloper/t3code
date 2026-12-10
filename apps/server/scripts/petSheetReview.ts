import { encodePng, resizeImage, type RgbaImage } from "../src/bots/pets/PetSheet.ts";

const PREVIEW_SIZE = 128;
const GAP = 8;
const LIGHT = [245, 245, 245] as const;
const DARK = [28, 28, 32] as const;

/** Draws `frame` over `target` at `left`, `top`, composited onto a solid `background`. */
const paint = (
  target: RgbaImage,
  frame: RgbaImage,
  left: number,
  top: number,
  background: readonly [number, number, number],
) => {
  for (let y = 0; y < frame.height; y += 1) {
    for (let x = 0; x < frame.width; x += 1) {
      const from = (y * frame.width + x) * 4;
      const to = ((top + y) * target.width + left + x) * 4;
      const alpha = frame.data[from + 3]! / 255;
      for (let channel = 0; channel < 3; channel += 1) {
        target.data[to + channel] = Math.round(
          frame.data[from + channel]! * alpha + background[channel]! * (1 - alpha),
        );
      }
      target.data[to + 3] = 255;
    }
  }
};

/**
 * For each changed state, its old frames above its new ones, on a light half and a dark half,
 * so a reviewer sees both how the motion changed and how its edges sit on either theme.
 */
export const contactSheet = (
  states: ReadonlyArray<{
    readonly before: ReadonlyArray<RgbaImage>;
    readonly after: ReadonlyArray<RgbaImage>;
  }>,
): RgbaImage => {
  const halfWidth = 4 * PREVIEW_SIZE + 5 * GAP;
  const blockHeight = 2 * PREVIEW_SIZE + 3 * GAP;
  const width = halfWidth * 2;
  const height = states.length * blockHeight + GAP;
  const sheet: RgbaImage = { width, height, data: new Uint8Array(width * height * 4) };
  for (const [half, color] of [LIGHT, DARK].entries()) {
    for (let y = 0; y < height; y += 1) {
      for (let x = half * halfWidth; x < (half + 1) * halfWidth; x += 1) {
        sheet.data.set([...color, 255], (y * width + x) * 4);
      }
    }
    states.forEach(({ before, after }, stateIndex) => {
      [before, after].forEach((frames, row) => {
        frames.forEach((frame, column) => {
          paint(
            sheet,
            resizeImage(frame, PREVIEW_SIZE, PREVIEW_SIZE),
            half * halfWidth + GAP + column * (PREVIEW_SIZE + GAP),
            stateIndex * blockHeight + GAP + row * (PREVIEW_SIZE + GAP),
            color,
          );
        });
      });
    });
  }
  return sheet;
};

const CRC_TABLE = Array.from({ length: 256 }, (_, value) => {
  let crc = value;
  for (let bit = 0; bit < 8; bit += 1) crc = crc & 1 ? 0xedb88320 ^ (crc >>> 1) : crc >>> 1;
  return crc >>> 0;
});

const crc32 = (bytes: Uint8Array) => {
  let crc = 0xffffffff;
  for (const byte of bytes) crc = CRC_TABLE[(crc ^ byte) & 0xff]! ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
};

const concat = (parts: ReadonlyArray<Uint8Array>) => {
  const out = new Uint8Array(parts.reduce((total, part) => total + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
};

const chunk = (type: string, body: Uint8Array) => {
  const out = new Uint8Array(body.length + 12);
  const view = new DataView(out.buffer);
  view.setUint32(0, body.length);
  out.set(new TextEncoder().encode(type), 4);
  out.set(body, 8);
  view.setUint32(body.length + 8, crc32(out.subarray(4, body.length + 8)));
  return out;
};

const PNG_SIGNATURE = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);

/** A PNG's chunks after its signature. */
const readChunks = (png: Uint8Array) => {
  const view = new DataView(png.buffer, png.byteOffset, png.byteLength);
  const chunks: Array<{ readonly type: string; readonly body: Uint8Array }> = [];
  for (let offset = PNG_SIGNATURE.length; offset < png.length;) {
    const length = view.getUint32(offset);
    chunks.push({
      type: new TextDecoder().decode(png.subarray(offset + 4, offset + 8)),
      body: png.subarray(offset + 8, offset + 8 + length),
    });
    offset += length + 12;
  }
  return chunks;
};

/**
 * An animated PNG of `frames`, each shown `frameMs`, looping forever. Each frame is encoded as its
 * own PNG and its image data moved into APNG frame chunks.
 */
export const animatedPng = (frames: ReadonlyArray<RgbaImage>, frameMs: number) => {
  const scaled = frames.map((frame) => resizeImage(frame, PREVIEW_SIZE, PREVIEW_SIZE));
  const encoded = scaled.map((frame) => readChunks(encodePng(frame)));
  const header = encoded[0]!.find((entry) => entry.type === "IHDR")!;
  const control = new Uint8Array(8);
  new DataView(control.buffer).setUint32(0, frames.length);
  const parts = [PNG_SIGNATURE, chunk("IHDR", header.body), chunk("acTL", control)];
  let sequence = 0;
  encoded.forEach((chunks, index) => {
    const frameControl = new Uint8Array(26);
    const view = new DataView(frameControl.buffer);
    view.setUint32(0, sequence++);
    view.setUint32(4, PREVIEW_SIZE);
    view.setUint32(8, PREVIEW_SIZE);
    view.setUint16(20, frameMs);
    view.setUint16(22, 1000);
    // Clear to transparent before each frame, then replace the area.
    view.setUint8(24, 1);
    parts.push(chunk("fcTL", frameControl));
    for (const { type, body } of chunks) {
      if (type !== "IDAT") continue;
      if (index === 0) {
        parts.push(chunk("IDAT", body));
        continue;
      }
      const sequenced = new Uint8Array(body.length + 4);
      new DataView(sequenced.buffer).setUint32(0, sequence++);
      sequenced.set(body, 4);
      parts.push(chunk("fdAT", sequenced));
    }
  });
  parts.push(chunk("IEND", new Uint8Array()));
  return concat(parts);
};
