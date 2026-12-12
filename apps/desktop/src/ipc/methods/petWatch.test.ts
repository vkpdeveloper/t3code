import { describe, expect, it } from "vite-plus/test";

import { followDistance, WATCH_LOOK_GAP_MS, WATCH_START, watchStep } from "./petWatch.ts";

const still = new Uint8Array(640).fill(100);
const scrolled = new Uint8Array(640).fill(160);

describe("desktop pet watching", () => {
  it("looks once the window settles after a change, and no sooner than the gap", () => {
    const at = (nowMs: number, signature: Uint8Array, windowKey = "editor") => ({
      windowKey,
      signature,
      nowMs,
    });
    // The first check only learns the window.
    let step = watchStep(WATCH_START, at(WATCH_LOOK_GAP_MS, still));
    expect(step.look).toBe(false);
    // A scroll marks it changed, but the pet waits for it to settle.
    step = watchStep(step.progress, at(WATCH_LOOK_GAP_MS + 3_000, scrolled));
    expect(step.look).toBe(false);
    step = watchStep(step.progress, at(WATCH_LOOK_GAP_MS + 6_000, scrolled));
    expect(step.look).toBe(true);
    // Settled and unchanged: nothing new to look at.
    step = watchStep(step.progress, at(WATCH_LOOK_GAP_MS + 9_000, scrolled));
    expect(step.look).toBe(false);
    // Another change soon after waits out the gap, then looks.
    step = watchStep(step.progress, at(WATCH_LOOK_GAP_MS + 12_000, still));
    step = watchStep(step.progress, at(WATCH_LOOK_GAP_MS + 15_000, still));
    expect(step.look).toBe(false);
    step = watchStep(step.progress, at(2 * WATCH_LOOK_GAP_MS + 6_000, still));
    expect(step.look).toBe(true);
  });

  it("notices the user moving to another window", () => {
    const first = watchStep(WATCH_START, { windowKey: "editor", signature: still, nowMs: 0 });
    const moved = watchStep(first.progress, {
      windowKey: "browser",
      signature: still,
      nowMs: 3_000,
    });
    expect(moved.movedWindow).toBe(true);
    expect(moved.progress.dirty).toBe(true);
  });

  it("walks over to sit under the user's window, only when it is far and on this screen", () => {
    const workArea = { x: 0, y: 25, width: 1440, height: 875 };
    const window = { x: 100, y: 100, width: 600, height: 500 };
    expect(followDistance({ petX: 1300, petSize: 72, window, workArea })).toBe(628 - 1300);
    expect(followDistance({ petX: 650, petSize: 72, window, workArea })).toBe(0);
    const otherScreen = { ...window, x: 2000 };
    expect(followDistance({ petX: 1300, petSize: 72, window: otherScreen, workArea })).toBe(0);
  });
});
