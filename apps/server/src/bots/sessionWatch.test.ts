import { RunId, RuntimeRequestId } from "@t3tools/contracts";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import { botSessionWake, goalWakeStep, shouldWakeBot } from "./sessionWatch.ts";

const run = RunId.make("run-1");
const rest = { activeRunId: null, latestRunId: run, pendingRuntimeRequest: null } as const;
const request = (blocking?: boolean) => ({
  id: RuntimeRequestId.make("request-1"),
  kind: "user_input" as const,
  createdAt: DateTime.makeUnsafe(0),
  ...(blocking === undefined ? {} : { blocking }),
});

describe("botSessionWake", () => {
  it.each([
    [{ ...rest, status: "completed" as const }, "finished"],
    [{ ...rest, status: "failed" as const }, "failed"],
    [{ ...rest, status: "interrupted" as const }, "failed"],
    [
      { ...rest, activeRunId: run, status: "running" as const, pendingRuntimeRequest: request() },
      "needs-input",
    ],
    // Still working, a question it keeps working past, or never run: nothing to report.
    [{ ...rest, activeRunId: run, status: "running" as const }, null],
    [
      {
        ...rest,
        activeRunId: run,
        status: "running" as const,
        pendingRuntimeRequest: request(false),
      },
      null,
    ],
    [{ ...rest, latestRunId: null, status: "idle" as const }, null],
  ])("%o wakes for %s", (shell, kind) => {
    expect(botSessionWake(shell)?.kind ?? null).toBe(kind);
  });

  it("wakes once per transition", () => {
    const finished = botSessionWake({ ...rest, status: "completed" });
    expect(shouldWakeBot(finished, null)).toBe(true);
    expect(shouldWakeBot(finished, finished?.key ?? null)).toBe(false);
    const next = botSessionWake({ ...rest, latestRunId: RunId.make("run-2"), status: "completed" });
    expect(shouldWakeBot(next, finished?.key ?? null)).toBe(true);
  });
});

describe("goalWakeStep", () => {
  const day = 24 * 60 * 60 * 1000;

  it("follows up to the limit, tells the user once, then waits out the day", () => {
    let followUps = { count: 0, sinceMs: null as number | null };
    const steps: Array<string> = [];
    for (let wake = 0; wake < 5; wake += 1) {
      const next = goalWakeStep(followUps, 1_000 + wake, 2);
      steps.push(next.step);
      followUps = next.followUps;
    }
    expect(steps).toEqual(["follow-up", "follow-up", "limit-reached", "skip", "skip"]);
    expect(followUps.sinceMs).toBe(1_000);
    // A day after the first follow-up, a new window opens.
    expect(goalWakeStep(followUps, 1_000 + day, 2)).toEqual({
      step: "follow-up",
      followUps: { count: 1, sinceMs: 1_000 + day },
    });
  });
});
