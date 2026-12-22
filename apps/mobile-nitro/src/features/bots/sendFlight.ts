import type { ViewRef } from "nitro-ui-renderer";

// The message's row shows once the server lists it, well inside this.
const FLIGHT_LAPSES_MS = 5_000;

let flight: { readonly x: number; readonly y: number; readonly at: number } | null = null;

/** Remembers where the composer sat as a message left it, for the bubble that rises from there. */
export function captureSendFlight(composer: ViewRef | null): void {
  if (composer === null) {
    flight = null;
    return;
  }
  const { x, y, width } = composer.getFrameInWindow();
  flight = { x: x + width, y, at: Date.now() };
}

/** The composer's trailing top corner in the window, once per captured send. */
export function takeSendFlight(): { readonly x: number; readonly y: number } | null {
  const taken = flight;
  flight = null;
  return taken !== null && Date.now() - taken.at < FLIGHT_LAPSES_MS ? taken : null;
}

// Rows that arrived while the chat was open and have not played their entrance yet. Kept outside
// React because a recycled cell shows a row again that already came in.
const entering = new Set<string>();

export function markRowEntering(rowId: string): void {
  entering.add(rowId);
}

export function takeRowEntrance(rowId: string): boolean {
  return entering.delete(rowId);
}
