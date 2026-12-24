import { RunId } from "@t3tools/contracts/baseSchemas";
import { describe, expect, it } from "vite-plus/test";

import { SCREEN_GLANCE_MIN_GAP_MS, nextScreenWatch, screenGlanceStep } from "./screenWatch.ts";

const watching = { screenWatch: { since: "2026-12-12T09:00:00.000Z" }, recentRuns: [] };

describe("screenGlanceStep", () => {
  it("wakes only a watching bot, at most once per gap, and never over a running glance", () => {
    const nowMs = 1_000_000;
    expect(
      screenGlanceStep({
        bot: { recentRuns: [] },
        lastGlanceAtMs: undefined,
        nowMs,
      }),
    ).toBe("not-watching");
    expect(screenGlanceStep({ bot: watching, lastGlanceAtMs: undefined, nowMs })).toBe("wake");
    expect(
      screenGlanceStep({
        bot: watching,
        lastGlanceAtMs: nowMs - SCREEN_GLANCE_MIN_GAP_MS + 1,
        nowMs,
      }),
    ).toBe("too-soon");
    expect(
      screenGlanceStep({ bot: watching, lastGlanceAtMs: nowMs - SCREEN_GLANCE_MIN_GAP_MS, nowMs }),
    ).toBe("wake");
    const running = {
      ...watching,
      recentRuns: [
        {
          runId: RunId.make("run-1"),
          trigger: "glance" as const,
          outcome: "running" as const,
          at: "2026-12-12T09:01:00.000Z",
        },
      ],
    };
    expect(screenGlanceStep({ bot: running, lastGlanceAtMs: undefined, nowMs })).toBe("busy");
  });
});

describe("nextScreenWatch", () => {
  it("keeps the start of a watch already on and clears it when turned off", () => {
    const now = "2026-12-12T10:00:00.000Z";
    expect(nextScreenWatch(watching.screenWatch, true, now)).toBe(watching.screenWatch);
    expect(nextScreenWatch(undefined, true, now)).toEqual({ since: now });
    expect(nextScreenWatch(watching.screenWatch, false, now)).toBeUndefined();
  });
});
