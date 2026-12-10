import { RunId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import { botHiddenRuns, botUnreadCount, resolveBotPetState, visibleBotTurnItems } from "./bots.ts";

const quiet = RunId.make("run-quiet");
const replied = RunId.make("run-replied");
const delegateWake = RunId.make("run-delegate-wake");
const userAsked = RunId.make("run-user-asked");
const recentRuns = [
  { runId: quiet, outcome: "stayed_quiet" as const, at: "2026-12-09T10:00:00.000Z" },
  { runId: replied, outcome: "replied" as const, at: "2026-12-09T11:00:00.000Z" },
];

describe("bot timeline", () => {
  it.each([
    { item: { type: "user_message", runId: replied, scheduledTaskId: "task-1" }, hidden: true },
    { item: { type: "user_message", runId: replied, messageId: "bot-session:1" }, hidden: true },
    {
      item: { type: "user_message", runId: replied, messageId: "message:pr-watch:1" },
      hidden: true,
    },
    // A delegated task's result that woke the bot while nobody watched; only its reply shows.
    { item: { type: "user_message", runId: delegateWake, messageId: "m-2" }, hidden: true },
    { item: { type: "assistant_message", runId: delegateWake }, hidden: false },
    // The same result after a turn the user asked for shows as in any thread.
    { item: { type: "user_message", runId: userAsked, messageId: "m-3" }, hidden: false },
    { item: { type: "user_message", runId: replied }, hidden: false },
    { item: { type: "assistant_message", runId: replied }, hidden: false },
    { item: { type: "assistant_message", runId: quiet }, hidden: true },
  ] as const)("hides wake prompts and quiet runs: $item.type in $item.runId", (row) => {
    const runs = [
      ...recentRuns,
      {
        runId: delegateWake,
        trigger: "task" as const,
        outcome: "replied" as const,
        at: "2026-12-09T11:10:00.000Z",
      },
    ];
    const rows = [{ item: row.item }];
    expect(visibleBotTurnItems(rows, botHiddenRuns({ recentRuns: runs })).length === 0).toBe(
      row.hidden,
    );
  });

  it("keeps a run the user wrote into, even when it ended quiet", () => {
    const typed = {
      item: { type: "user_message", runId: quiet, messageId: "m-4", createdBy: "user" },
    } as const;
    const reply = { item: { type: "assistant_message", runId: quiet } } as const;
    const wake = {
      item: { type: "user_message", runId: quiet, scheduledTaskId: "task-1" },
    } as const;
    expect(visibleBotTurnItems([wake, typed, reply], botHiddenRuns({ recentRuns }))).toEqual([
      typed,
      reply,
    ]);
  });

  it("opens a bot maker's thread on its first question, and leaves other threads alone", () => {
    const brief = {
      item: { type: "user_message", runId: replied, messageId: "bot-maker:1" },
    } as const;
    const question = { item: { type: "assistant_message", runId: replied } } as const;
    expect(visibleBotTurnItems([brief, question], null)).toEqual([question]);
    const plain = [
      { item: { type: "user_message", runId: replied, messageId: "m-1" } } as const,
      question,
    ];
    expect(visibleBotTurnItems(plain, null)).toBe(plain);
  });
});

describe("an unattended run in flight", () => {
  it("shows its live work, and stays out of the unread count until it settles", () => {
    const running = RunId.make("run-running");
    const runs = [
      { runId: running, outcome: "running" as const, at: "2026-12-09T11:45:00.000Z" },
      ...recentRuns,
    ];
    const work = [
      { item: { type: "command_execution", runId: running } },
      { item: { type: "subagent", runId: running } },
    ] as const;
    expect(visibleBotTurnItems(work, botHiddenRuns({ recentRuns: runs }))).toEqual(work);
    // Its turn completed before the bot's run log recorded how it ended.
    expect(
      botUnreadCount({
        recentRuns: runs,
        lastVisitedAt: "2026-12-09T11:30:00.000Z",
        latestRun: { runId: running, status: "completed", completedAt: "2026-12-09T12:00:00.000Z" },
      }),
    ).toBe(0);
  });
});

describe("botUnreadCount", () => {
  it("counts replies since the visit and never quiet runs", () => {
    expect(
      botUnreadCount({ recentRuns, lastVisitedAt: "2026-12-09T09:00:00.000Z", latestRun: null }),
    ).toBe(1);
  });

  it("counts the reply to the user's own message once", () => {
    const own = {
      runId: RunId.make("run-own"),
      status: "completed",
      completedAt: "2026-12-09T12:00:00.000Z",
    };
    expect(
      botUnreadCount({ recentRuns, lastVisitedAt: "2026-12-09T11:30:00.000Z", latestRun: own }),
    ).toBe(1);
    // The latest run was the quiet routine: nothing new.
    expect(
      botUnreadCount({
        recentRuns,
        lastVisitedAt: "2026-12-09T09:00:00.000Z",
        latestRun: { runId: quiet, status: "completed", completedAt: "2026-12-09T10:00:00.000Z" },
      }),
    ).toBe(1);
  });
});

describe("resolveBotPetState", () => {
  const base = {
    status: "ready" as const,
    paused: false,
    unreadCount: 0,
    hovered: false,
    live: null,
    lastActiveAtMs: 0,
    nowMs: 60_000,
  };
  it.each([
    [{ status: "approval" as const, hovered: true }, "needs-you"],
    [{ status: "failed" as const }, "oops"],
    [{ status: "working" as const, live: "reply" as const }, "talking"],
    [{ status: "working" as const, live: "search" as const }, "searching"],
    [{ status: "working" as const, live: "reasoning" as const }, "thinking"],
    [{ status: "working" as const }, "working"],
    [{ hovered: true, unreadCount: 2 }, "greeting"],
    [{ unreadCount: 2 }, "happy"],
    [{ paused: true }, "sleeping"],
    [{ nowMs: 2 * 60 * 60 * 1_000 }, "sleeping"],
    [{}, "idle"],
  ] as const)("%o is %s", (overrides, state) => {
    expect(resolveBotPetState({ ...base, ...overrides })).toBe(state);
  });
});
