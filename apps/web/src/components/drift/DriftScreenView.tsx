import type { DriftScreen } from "@t3tools/contracts/drift";
import type { DesktopDriftOverlayBridge, DriftScreenRoom } from "@t3tools/contracts/ipc";
import { useEffect, useState } from "react";

import { brightnessUnder, placeText } from "./driftPlacement";

/** Small but readable; `drift_show`'s `scale` grows it from here. */
const BASE_PX = 28;
const LINE_HEIGHT = 1.2;
const FONT_FAMILY = "-apple-system, BlinkMacSystemFont, system-ui, sans-serif";
const FONT_WEIGHT = 500;
/**
 * No box behind the text: white with a soft dark shadow, or near black with a soft light one
 * where the screen under it is light.
 */
const ON_DARK = {
  color: "#fff",
  textShadow: "0 1px 2px rgb(0 0 0 / 0.5), 0 0 0.3em rgb(0 0 0 / 0.35)",
};
const ON_LIGHT = {
  color: "#1d1d1f",
  textShadow: "0 1px 2px rgb(255 255 255 / 0.6), 0 0 0.3em rgb(255 255 255 / 0.5)",
};
const LIGHT_SCREEN = 0.6;
const inkFor = (brightness: number | null) =>
  brightness !== null && brightness > LIGHT_SCREEN ? ON_LIGHT : ON_DARK;
/** Lines wrap at this many font sizes wide, unless the text fills the screen. */
const LINE_EMS = 24;
const CALLOUT_MAX_PX = 96;
const RING_PX = 64;

let measure: CanvasRenderingContext2D | null = null;

/** How `text` wraps at `size` pixels in `width`: its rows and widest row, or null when a word is wider. */
function wrap(text: string, size: number, width: number) {
  measure ??= document.createElement("canvas").getContext("2d");
  if (measure === null) return null;
  measure.font = `${FONT_WEIGHT} ${size}px ${FONT_FAMILY}`;
  const space = measure.measureText(" ").width;
  let rows = 0;
  let widest = 0;
  for (const line of text.split("\n")) {
    rows += 1;
    let used = 0;
    for (const word of line.split(" ")) {
      const wide = measure.measureText(word).width;
      if (wide > width) return null;
      if (used > 0 && used + space + wide > width) {
        rows += 1;
        used = wide;
      } else {
        used += (used > 0 ? space : 0) + wide;
      }
      widest = Math.max(widest, used);
    }
  }
  return { rows, widest };
}

/** The largest whole font size at which `text` wraps to fit `width` by `height`. */
function fittedSize(text: string, width: number, height: number): number {
  let low = 8;
  let high = Math.ceil(height / LINE_HEIGHT);
  while (low < high) {
    const size = Math.ceil((low + high) / 2);
    const rows = wrap(text, size, width)?.rows;
    if (rows !== undefined && rows * size * LINE_HEIGHT <= height) low = size;
    else high = size - 1;
  }
  return low;
}

/**
 * What Drift's agent shows across the screen with `drift_show`: plain text, placed where it covers
 * the least unless the agent named a place, or a ring around a spot it points at. The window is
 * click-through, and the text fades in once.
 */
export function DriftScreenView({ bridge }: { readonly bridge: DesktopDriftOverlayBridge }) {
  const [screen, setScreen] = useState<DriftScreen | null>(null);
  const [room, setRoom] = useState<DriftScreenRoom | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- shows what the desktop sends
  useEffect(() => bridge.onState((state) => setScreen(state.screen)), [bridge]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop measures the screen each time this window comes up
  useEffect(() => bridge.onRoom(setRoom), [bridge]);
  if (screen === null) return null;
  const { point, text } = screen;
  const view = { width: window.innerWidth, height: window.innerHeight };
  const textStyle = { lineHeight: LINE_HEIGHT, fontFamily: FONT_FAMILY, fontWeight: FONT_WEIGHT };
  if (point !== null) {
    // Beside the ring, on the side with room.
    const left = point.x < view.width * 0.6;
    const fontSize = Math.min(BASE_PX * screen.scale, CALLOUT_MAX_PX);
    const labelWidth = view.width * 0.25;
    const ink = inkFor(
      brightnessUnder(room, view, {
        x: left ? point.x + RING_PX / 2 : point.x - RING_PX / 2 - labelWidth,
        y: point.y - fontSize,
        width: labelWidth,
        height: fontSize * 2,
      }),
    );
    return (
      <div key={screen.id} className="relative h-screen w-screen">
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
            className="absolute max-w-[40vw] whitespace-pre-line"
            style={{
              ...textStyle,
              ...ink,
              fontSize,
              top: Math.max(8, point.y - (fontSize * LINE_HEIGHT) / 2),
              ...(left
                ? { left: point.x + RING_PX / 2 + 12 }
                : { right: view.width - point.x + RING_PX / 2 + 12 }),
            }}
          >
            {text}
          </div>
        )}
      </div>
    );
  }
  if (text === null) return null;
  const margin = Math.round(Math.min(view.width, view.height) * 0.04);
  const fitted = fittedSize(text, view.width - 2 * margin, view.height - 2 * margin);
  const fontSize = Math.min(fitted, (screen.fill ? fitted : BASE_PX) * screen.scale);
  const lineWidth = screen.fill
    ? view.width - 2 * margin
    : Math.min(view.width - 2 * margin, fontSize * LINE_EMS);
  const rows = wrap(text, fontSize, lineWidth);
  const box = {
    width: rows?.widest ?? lineWidth,
    height: (rows?.rows ?? 1) * fontSize * LINE_HEIGHT,
  };
  const spot = placeText({ position: screen.position, room, view, box, margin });
  const ink = inkFor(brightnessUnder(room, view, { ...spot, ...box }));
  return (
    <div
      key={screen.id}
      className="absolute text-center whitespace-pre-line transition-opacity duration-150 starting:opacity-0"
      style={{
        ...textStyle,
        ...ink,
        fontSize,
        width: lineWidth,
        // Centered on the chosen box, so lines wrap where they were measured.
        left: spot.x + box.width / 2 - lineWidth / 2,
        top: spot.y,
      }}
    >
      {text}
    </div>
  );
}
