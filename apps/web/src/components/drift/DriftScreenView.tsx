import type { DesktopDriftOverlayBridge, DriftScreen } from "@t3tools/contracts";
import { useEffect, useState } from "react";

const SIZE_PX: Record<DriftScreen["size"], number> = {
  small: 40,
  medium: 72,
  large: 160,
  max: Number.POSITIVE_INFINITY,
};
const LINE_HEIGHT = 1.15;
const FONT_FAMILY = `-apple-system, BlinkMacSystemFont, "Inter Variable", "Segoe UI", system-ui, sans-serif`;
// The text's panel pads it by this much of its font size on each side.
const PAD_X = 0.4;
const PAD_Y = 0.15;
const CALLOUT_PX = 28;
const RING_PX = 64;

let measure: CanvasRenderingContext2D | null = null;

/** Rows `text` wraps into at `size` pixels in `width`, or Infinity when a word alone is wider. */
function rowsAt(text: string, size: number, width: number): number {
  measure ??= document.createElement("canvas").getContext("2d");
  if (measure === null) return Number.POSITIVE_INFINITY;
  measure.font = `600 ${size}px ${FONT_FAMILY}`;
  const space = measure.measureText(" ").width;
  let rows = 0;
  for (const line of text.split("\n")) {
    rows += 1;
    let used = 0;
    for (const word of line.split(" ")) {
      const wide = measure.measureText(word).width;
      if (wide > width) return Number.POSITIVE_INFINITY;
      if (used > 0 && used + space + wide > width) {
        rows += 1;
        used = wide;
      } else {
        used += (used > 0 ? space : 0) + wide;
      }
    }
  }
  return rows;
}

/** The largest whole font size at which `text` wraps to fit `width` by `height`. */
function fittedSize(text: string, width: number, height: number): number {
  let low = 8;
  let high = Math.ceil(height / LINE_HEIGHT);
  while (low < high) {
    const size = Math.ceil((low + high) / 2);
    const inner = width - 2 * PAD_X * size;
    const fits =
      inner > 0 && rowsAt(text, size, inner) * size * LINE_HEIGHT + 2 * PAD_Y * size <= height;
    if (fits) low = size;
    else high = size - 1;
  }
  return low;
}

/**
 * What Drift's agent shows across the screen with `drift_show`: text on a dark panel, and a ring
 * around a spot it points at. The window is click-through, and the text fades in once.
 */
export function DriftScreenView({ bridge }: { readonly bridge: DesktopDriftOverlayBridge }) {
  const [screen, setScreen] = useState<DriftScreen | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- shows what the desktop sends
  useEffect(() => bridge.onState((state) => setScreen(state.screen)), [bridge]);
  if (screen === null) return null;
  const { point, text } = screen;
  if (point !== null) {
    // Beside the ring, on the side with room.
    const left = point.x < window.innerWidth * 0.6;
    return (
      <div key={screen.id} className="relative h-screen w-screen font-sans">
        <span
          aria-hidden
          className="absolute rounded-full border-4 border-primary ring-3 ring-white"
          style={{
            left: point.x - RING_PX / 2,
            top: point.y - RING_PX / 2,
            width: RING_PX,
            height: RING_PX,
          }}
        />
        {text === null ? null : (
          <div
            className="absolute max-w-[40vw] rounded-xl bg-black/80 px-3 py-1.5 font-semibold whitespace-pre-line text-white shadow-lg"
            style={{
              fontSize: CALLOUT_PX,
              lineHeight: LINE_HEIGHT,
              top: Math.max(8, point.y - CALLOUT_PX),
              ...(left
                ? { left: point.x + RING_PX / 2 + 12 }
                : { right: window.innerWidth - point.x + RING_PX / 2 + 12 }),
            }}
          >
            {text}
          </div>
        )}
      </div>
    );
  }
  if (text === null) return null;
  const margin = Math.round(Math.min(window.innerWidth, window.innerHeight) * 0.04);
  const fontSize = Math.min(
    SIZE_PX[screen.size],
    fittedSize(text, window.innerWidth - 2 * margin, window.innerHeight - 2 * margin),
  );
  return (
    <div
      key={screen.id}
      className={
        screen.position === "top"
          ? "flex h-screen w-screen items-start justify-center"
          : screen.position === "bottom"
            ? "flex h-screen w-screen items-end justify-center"
            : "flex h-screen w-screen items-center justify-center"
      }
      style={{ padding: margin }}
    >
      <div
        className="bg-black/80 text-center font-semibold whitespace-pre-line text-white shadow-lg transition-opacity duration-150 starting:opacity-0"
        style={{
          fontSize,
          lineHeight: LINE_HEIGHT,
          fontFamily: FONT_FAMILY,
          padding: `${PAD_Y}em ${PAD_X}em`,
          borderRadius: "0.2em",
        }}
      >
        {text}
      </div>
    </div>
  );
}
