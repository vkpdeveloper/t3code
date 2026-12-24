import { RunId, RuntimeRequestId } from "@t3tools/contracts/baseSchemas";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import {
  addToWatchAllBatch,
  botSentKey,
  botSessionWake,
  botSessionWakeText,
  freshWakes,
  goalWakeStep,
  letGoStep,
  rememberWakeKeys,
  remoteSessionWakes,
  remoteWatchEndReason,
  userMessageWake,
  WATCH_IDLE_MS,
  wakesWatchAll,
  watchEndReason,
  watchRevives,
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

  it("tells a user's stop from a failure, and wakes nobody for an agent's", () => {
    const stopped = { ...rest, status: "interrupted" as const };
    expect(botSessionWake(stopped, "user")?.kind).toBe("stopped");
    expect(botSessionWake(stopped, "agent")).toBeNull();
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

  it("wakes for the last run's end with its reply, and not while the session works again", () => {
    const items = [{ type: "assistant_message", text: "Fixed the login." }] as const;
    const recentRuns = [runOf("run-2", "running"), runOf("run-1", "completed")];
    expect(remoteSessionWakes({ thread, recentRuns, items })).toEqual([]);
    expect(
      remoteSessionWakes({
        thread: { ...thread, activeRunId: null },
        recentRuns: [runOf("run-2", "completed"), ...recentRuns.slice(1)],
        items,
      }),
    ).toEqual([
      { kind: "finished", key: "run:run-2", detail: "completed", excerpt: "Fixed the login." },
    ]);
  });
});

describe("botSessionWakeText", () => {
  const entry = (title: string, excerpt?: string) => ({
    session: { threadId: `thread-${title}`, title },
    wakes: [
      {
        kind: "finished" as const,
        key: `run:${title}`,
        detail: "completed",
        ...(excerpt === undefined ? {} : { excerpt }),
      },
    ],
    goal: null,
  });

  it("asks for a read only when the wake does not carry the reply", () => {
    const told = botSessionWakeText([entry("Fix login", "Fixed.")]);
    expect(told).toContain("Fixed.");
    expect(told).toContain("only if you need it");
    expect(botSessionWakeText([entry("Fix login")])).toContain("Read it with `t3_thread_read`");
  });

  it("puts sessions that ended together in one wake", () => {
    const text = botSessionWakeText([entry("Fix login", "Fixed."), entry("Docs", "Written.")]);
    expect(text).toContain("Fixed.");
    expect(text).toContain("Written.");
    expect(text.match(/bot_stay_quiet/g)).toHaveLength(1);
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

describe("watchEndReason", () => {
  const at = (ms: number) => DateTime.makeUnsafe(ms);
  const day = WATCH_IDLE_MS;
  const finished = {
    deletedAt: null,
    archivedAt: null,
    settledOverride: null,
    activeRunId: null,
    pendingRuntimeRequest: null,
    createdAt: at(0),
    latestRunStartedAt: at(1_000),
    latestRunCompletedAt: at(2_000),
    latestUserMessageAt: at(1_000),
    lastVisitedAt: null,
    snoozedUntil: null,
  } as const;
  const later = 2_000 + day;

  it.each([
    ["rested a day", finished, 0, later, "idle"],
    ["rested less than a day", finished, 0, later - 1, null],
    ["was just read by the bot", finished, later - 1, later, null],
    ["was opened by the user", { ...finished, lastVisitedAt: at(later - 1) }, 0, later, null],
    ["is still running", { ...finished, activeRunId: run }, 0, later, null],
    ["waits on the user", { ...finished, pendingRuntimeRequest: request() }, 0, later, null],
    ["is snoozed past now", { ...finished, snoozedUntil: at(later + day) }, 0, later, null],
    ["was archived", { ...finished, archivedAt: at(3_000) }, 0, 3_000, "archived"],
    // Settling on its own after days idle looks the same as the user settling.
    ["was settled", { ...finished, settledOverride: "settled" as const }, 0, 3_000, "settled"],
    ["was deleted", { ...finished, deletedAt: at(3_000) }, 0, 3_000, "deleted"],
  ])("a thread that %s", (_name, shell, touchedAtMs, nowMs, reason) => {
    expect(watchEndReason(shell, { touchedAtMs, goal: null }, nowMs)).toBe(reason);
  });

  it("ends the watch of a thread that is gone", () => {
    expect(watchEndReason(null, { touchedAtMs: 0, goal: null }, 0)).toBe("deleted");
  });

  it("keeps a watch with a goal however long it rests, here or on a linked machine", () => {
    const watch = { touchedAtMs: 0, goal: "Precision and recall at least 99%" };
    expect(watchEndReason(finished, watch, later + day)).toBeNull();
    expect(watchEndReason({ ...finished, archivedAt: at(3_000) }, watch, 3_000)).toBe("archived");
    const remote = {
      activeRunId: null,
      pendingRequestCount: 0,
      updatedAt: DateTime.formatIso(at(2_000)),
      snoozedUntil: null,
      archived: false,
      settled: false,
    };
    expect(remoteWatchEndReason(remote, { touchedAtMs: 0, goal: null }, later)).toBe("idle");
    expect(remoteWatchEndReason(remote, watch, later + day)).toBeNull();
    // The user setting it aside there still ends it, so nothing follows it forever.
    expect(remoteWatchEndReason({ ...remote, archived: true }, watch, 3_000)).toBe("archived");
    expect(remoteWatchEndReason({ ...remote, settled: true }, watch, 3_000)).toBe("settled");
  });
});

describe("letGoStep", () => {
  const thread = {
    activeRunId: null,
    pendingRequestCount: 0,
    updatedAt: DateTime.formatIso(DateTime.makeUnsafe(0)),
    snoozedUntil: null,
    archived: false,
    settled: false,
  };
  const finished = (runId: string) => ({
    kind: "finished" as const,
    key: `run:${runId}`,
    detail: "",
  });
  const watch = { touchedAtMs: 0, recentWakeKeys: ["run:run-1"] };

  it("brings a let-go watch back for a finish it has not seen, such as work the user sent", () => {
    expect(letGoStep(thread, watch, [finished("run-1")], 1_000)).toBeNull();
    expect(letGoStep(thread, watch, [finished("run-2"), finished("run-1")], 1_000)).toBe("revive");
  });

  it("stops following it once the session rests a day or is set aside", () => {
    expect(letGoStep(thread, watch, [finished("run-1")], WATCH_IDLE_MS)).toBe("idle");
    expect(letGoStep({ ...thread, archived: true }, watch, [finished("run-2")], 1_000)).toBe(
      "archived",
    );
  });
});

describe("watchRevives", () => {
  it("undoing what ended a watch brings it back; new work only for a thread the bot started", () => {
    expect(watchRevives("archived", "unarchived", false)).toBe(true);
    expect(watchRevives("settled", "unsettled", false)).toBe(true);
    expect(watchRevives("settled", "unarchived", true)).toBe(false);
    expect(watchRevives("idle", "new-work", true)).toBe(true);
    expect(watchRevives("idle", "new-work", false)).toBe(false);
    expect(watchRevives("deleted", "new-work", true)).toBe(false);
    // One the bot let go comes back on any new work, even work the user started.
    expect(watchRevives("bot", "new-work", false)).toBe(true);
    expect(watchRevives("bot", "unarchived", false)).toBe(false);
  });
});

describe("wakesWatchAll", () => {
  it("wakes for a failure or a request, not a plain finish or the user's own stop", () => {
    const wake = (kind: "finished" | "failed" | "stopped" | "needs-input") => ({
      kind,
      key: kind,
      detail: "",
    });
    expect(
      (["finished", "failed", "stopped", "needs-input"] as const).filter((kind) =>
        wakesWatchAll(wake(kind)),
      ),
    ).toEqual(["failed", "needs-input"]);
  });
});
