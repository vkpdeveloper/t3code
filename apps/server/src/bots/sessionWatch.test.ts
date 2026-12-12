import { RunId, RuntimeRequestId } from "@t3tools/contracts";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import {
  addToWatchAllBatch,
  botSentKey,
  botSessionWake,
  freshWakes,
  goalWakeStep,
  rememberWakeKeys,
  remoteSessionWakes,
  runEndWake,
  userMessageWake,
} from "./sessionWatch.ts";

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
    // A question the run keeps working past still wants its answer now, mid-run.
    [
      {
        ...rest,
        activeRunId: run,
        status: "running" as const,
        pendingRuntimeRequest: request(false),
      },
      "needs-input",
    ],
    // Still working, or never run: nothing to report.
    [{ ...rest, activeRunId: run, status: "running" as const }, null],
    [{ ...rest, latestRunId: null, status: "idle" as const }, null],
  ])("%o wakes for %s", (shell, kind) => {
    expect(botSessionWake(shell)?.kind ?? null).toBe(kind);
  });

  it("wakes once per transition", () => {
    const finished = botSessionWake({ ...rest, status: "completed" });
    if (finished === null) throw new Error("expected a wake");
    expect(freshWakes([finished], [])).toEqual([finished]);
    expect(freshWakes([finished], [finished.key])).toEqual([]);
    const next = botSessionWake({ ...rest, latestRunId: RunId.make("run-2"), status: "completed" });
    expect(freshWakes(next === null ? [] : [next], [finished.key])).toHaveLength(1);
  });
});

describe("runEndWake", () => {
  const ended = (status: "completed" | "interrupted") => ({
    id: run,
    status,
    startedAt: DateTime.makeUnsafe(1_000),
  });
  const busyAgain = {
    status: "running" as const,
    activeRunId: RunId.make("run-2"),
    latestRunId: RunId.make("run-2"),
    pendingRuntimeRequest: null,
    latestVisibleMessage: null,
    latestUserAuthoredMessageAt: DateTime.makeUnsafe(5_000),
  };

  // The user answering a finished run within seconds left a bot polling the thread seeing only
  // "running"; the run's own end still wakes the bot, and says who started the next one.
  it("wakes for a run the user followed up at once", () => {
    expect(runEndWake(ended("completed"), busyAgain, undefined)).toMatchObject({
      kind: "finished",
      key: "run:run-1",
      nextRun: "user",
    });
  });

  it("tells a user's stop from a failure, and wakes nobody for an agent's", () => {
    expect(runEndWake(ended("interrupted"), busyAgain, "user")?.kind).toBe("stopped");
    expect(runEndWake(ended("interrupted"), busyAgain, undefined)?.kind).toBe("failed");
    expect(runEndWake(ended("interrupted"), busyAgain, "agent")).toBeNull();
  });
});

describe("freshWakes", () => {
  it("wakes for the user's message only once the bot has followed up since the last", () => {
    const first = userMessageWake("message-1", "I'll take it from here");
    expect(freshWakes([first], [])).toEqual([]);
    const followedUp = rememberWakeKeys([], [botSentKey("message-0")]);
    expect(freshWakes([first], followedUp)).toEqual([first]);
    const told = rememberWakeKeys(followedUp, [first.key]);
    expect(freshWakes([userMessageWake("message-2", "and this")], told)).toEqual([]);
  });
});

describe("remoteSessionWakes", () => {
  const thread = {
    activeRunId: RunId.make("run-2") as RunId | null,
    latestRunId: RunId.make("run-2"),
    archived: false,
    snoozed: false,
    snoozedUntil: null,
    settled: false,
    settledAt: null,
    pendingRequestCount: 0,
  };
  const runOf = (id: string, status: "completed" | "running") => ({
    runId: RunId.make(id),
    status,
    startedAt: "2026-12-11T03:00:00.000Z",
  });

  it("wakes once for a run that ended between two reads while the next one runs", () => {
    const read = {
      thread,
      recentRuns: [runOf("run-2", "running"), runOf("run-1", "completed")],
      items: [],
    };
    const wakes = remoteSessionWakes(read);
    expect(wakes).toMatchObject([{ kind: "finished", key: "run:run-1", nextRun: "run" }]);
    const seen = rememberWakeKeys(
      [],
      wakes.map((wake) => wake.key),
    );
    expect(freshWakes(remoteSessionWakes(read), seen)).toEqual([]);
  });
});

describe("addToWatchAllBatch", () => {
  it("keeps one entry per session and each transition once", () => {
    const session = { threadId: "thread-1", title: "Fix login" };
    const finished = { kind: "finished" as const, key: "run:run-1", detail: "completed" };
    const asks = { kind: "needs-input" as const, key: "request:r", detail: "user_input" };
    let batch = addToWatchAllBatch([], { session, wakes: [finished] });
    batch = addToWatchAllBatch(batch, { session, wakes: [finished, asks] });
    batch = addToWatchAllBatch(batch, {
      session: { threadId: "thread-2", title: "Docs" },
      wakes: [finished],
    });
    expect(batch.map((entry) => entry.wakes.map((wake) => wake.key))).toEqual([
      ["run:run-1", "request:r"],
      ["run:run-1"],
    ]);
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
