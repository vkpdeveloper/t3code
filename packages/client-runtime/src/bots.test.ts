import { BotId, ProviderInstanceId, RunId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import {
  botAmbientMotion,
  botChatActivity,
  botHiddenRuns,
  botPetCareMotion,
  botUnreadCount,
  resolveBotPetState,
  resolveBotPresence,
  visibleBotTurnItems,
} from "./bots.ts";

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

describe("pet presence", () => {
  const bot = {
    id: BotId.make("bot-1"),
    recentRuns: [],
    paused: false,
    updatedAt: "2026-12-10T10:00:00.000Z",
  };
  const nowMs = Date.parse("2026-12-10T10:05:00.000Z");
  const presence = (overrides: Partial<Parameters<typeof resolveBotPresence>[0]>) =>
    resolveBotPresence({
      bot,
      shell: null,
      lastVisitedAt: null,
      reaction: "happy",
      replying: false,
      nowMs,
      ambient: true,
      ...overrides,
    });

  it("never lets a reaction hide needs-you or oops", () => {
    expect(presence({ sessionsNeedYou: true })).toMatchObject({
      state: "needs-you",
      reacting: false,
      flourish: null,
    });
    const failed = presence({
      shell: {
        hasPendingApprovals: false,
        hasPendingUserInput: false,
        runtime: {
          status: "failed",
          activeRunId: null,
          providerInstanceId: ProviderInstanceId.make("codex"),
          providerName: null,
          lastError: "boom",
          updatedAt: "2026-12-10T10:04:00.000Z",
        },
        latestRun: null,
        updatedAt: "2026-12-10T10:04:00.000Z",
      },
    });
    expect(failed).toMatchObject({ state: "oops", reacting: false, flourish: null });
    expect(presence({}).state).toBe("happy");
  });

  it("picks the same flourish anywhere in a minute, and never two minutes running", () => {
    const ambient = (atMs: number) =>
      botAmbientMotion({
        botId: "bot-1",
        status: "working",
        nowMs: atMs,
        localHour: 14,
        workingSinceMs: null,
        waitingOnOthers: false,
        learned: ["zoomies"],
      });
    let previous: string | null = null;
    let played = 0;
    for (let minute = 0; minute < 600; minute += 1) {
      const start = nowMs + minute * 60_000;
      const pick = ambient(start);
      expect(ambient(start + 59_000)).toBe(pick);
      if (pick !== null) {
        expect(previous).toBeNull();
        played += 1;
      }
      previous = pick;
    }
    expect(played).toBeGreaterThan(0);
  });
  it("feeds with a learned eating motion and pets with a happy one, else plays happy", () => {
    const learned = ["backflip", "eating-carrot", "tail-wag"];
    expect(botPetCareMotion("feed", { learned })).toBe("eating-carrot");
    expect(botPetCareMotion("pet", { learned })).toBe("tail-wag");
    expect(botPetCareMotion("pet", { learned, moods: { backflip: ["happy"] } })).toBe("backflip");
    expect(botPetCareMotion("feed", { learned: ["great-leap"] })).toBe("happy");
    expect(botPetCareMotion("pet", { learned: [] })).toBe("happy");
  });
});

describe("botChatActivity", () => {
  const run = RunId.make("run-live");
  const step = (item: Record<string, unknown>) => ({
    item: { runId: run, status: "running", title: null, ...item } as never,
  });
  it.each([
    { item: { type: "command_execution", input: "rg -n deploy src | head" }, kind: "exploring" },
    { item: { type: "command_execution", input: "vp test run" }, kind: "running" },
    { item: { type: "file_change" }, kind: "building" },
    { item: { type: "dynamic_tool", toolName: "mcp__t3-code__preview_open" }, kind: "browsing" },
    { item: { type: "reasoning", text: "Hmm" }, kind: "thinking" },
  ])("names $item.type as $kind", ({ item, kind }) => {
    expect(botChatActivity([step(item)], run)?.kind).toBe(kind);
  });

  it("waits on a running subagent once its own step is done, and yields to a streaming reply", () => {
    const subagent = step({ type: "subagent", title: "Release notes" });
    const done = step({ type: "command_execution", input: "ls", status: "completed" });
    expect(botChatActivity([subagent, done], run)).toEqual({
      kind: "waiting",
      name: "Release notes",
      threadId: null,
    });
    const reply = step({ type: "assistant_message", streaming: true, text: "Checking" });
    expect(botChatActivity([subagent, done, reply], run)).toBeNull();
    expect(botChatActivity([reply], null)).toBeNull();
  });
});
