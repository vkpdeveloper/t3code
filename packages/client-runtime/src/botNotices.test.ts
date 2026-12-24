import {
  BotId,
  EnvironmentId,
  RunId,
  RuntimeRequestId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import type { Bot, BotRecentRun } from "@t3tools/contracts/bot";
import { describe, expect, it } from "vite-plus/test";

import {
  type BotNoticeMemory,
  type BotNoticeShell,
  botAskAlert,
  botOpenAsks,
  observeBotForNotice,
} from "./botNotices.ts";

const LAPTOP = EnvironmentId.make("laptop");
const BOT_THREAD = ThreadId.make("bot-thread");
const CHAT = { environmentId: LAPTOP, threadId: BOT_THREAD };
const SESSION = ThreadId.make("session");
const AT = "2026-12-12T11:59:30.000Z";
const ALLOWED = { answer: true, retry: true };

type NoticeBot = Parameters<typeof observeBotForNotice>[2];

const bot = (overrides: Partial<NoticeBot> = {}): NoticeBot => ({
  id: BotId.make("bot"),
  threadId: BOT_THREAD,
  recentRuns: [],
  muted: false,
  quietHours: null,
  ...overrides,
});

const shell = (overrides: Partial<BotNoticeShell> = {}): BotNoticeShell => ({
  hasPendingApprovals: false,
  hasPendingUserInput: false,
  runtime: null,
  archivedAt: null,
  latestRun: null,
  ...overrides,
});

const run = (runId: string, status: "running" | "completed") => ({
  runId: RunId.make(runId),
  status,
  requestedAt: "2026-12-12T11:59:00.000Z",
  completedAt: status === "completed" ? AT : null,
});

const card = (cardId: string): NonNullable<Bot["notice"]> => ({
  at: AT,
  notice: {
    _tag: "needs_you",
    threadId: BOT_THREAD,
    title: "Post the summary",
    request: "card",
    cardId,
  },
});

/** Feeds each step to the observer in order, returning what each announced. */
function observe(
  steps: ReadonlyArray<{ readonly bot: NoticeBot; readonly shell: BotNoticeShell | null }>,
) {
  let memory: BotNoticeMemory | undefined;
  return steps.map((step) => {
    const next = observeBotForNotice(memory, LAPTOP, step.bot, step.shell, {
      now: "2026-12-12T12:00:00.000Z",
    });
    memory = next.memory;
    return next.announcement;
  });
}

describe("observeBotForNotice", () => {
  it("announces a reply the user asked for once, when its run finishes", () => {
    const finished = shell({ latestRun: run("r1", "completed") });
    expect(
      observe([
        { bot: bot(), shell: shell({ latestRun: run("r1", "running") }) },
        { bot: bot(), shell: finished },
        { bot: bot(), shell: finished },
      ]),
    ).toEqual([
      null,
      expect.objectContaining({ notice: null, needsYou: false, threads: [CHAT] }),
      null,
    ]);
  });

  it("stays quiet for what was already there when the bot or its chat first loads", () => {
    const finished = shell({ latestRun: run("r1", "completed") });
    expect(
      observe([
        { bot: bot(), shell: null },
        { bot: bot(), shell: finished },
        { bot: bot(), shell: shell({ hasPendingApprovals: true }) },
      ]),
    ).toEqual([null, null, expect.objectContaining({ needsYou: true })]);
    expect(observe([{ bot: bot(), shell: shell({ hasPendingApprovals: true }) }])).toEqual([null]);
  });

  it("is about the session its news names as well as its own chat", () => {
    const goalMet = {
      runId: RunId.make("r1"),
      outcome: "replied",
      at: AT,
      notice: { _tag: "goal_met", threadId: SESSION, title: "Fix login" },
    } as const;
    const [, announcement] = observe([
      { bot: bot({ recentRuns: [{ ...goalMet, outcome: "running" }] }), shell: shell() },
      { bot: bot({ recentRuns: [goalMet] }), shell: shell() },
    ]);
    expect(announcement).toMatchObject({
      openThreadId: BOT_THREAD,
      threads: [CHAT, { environmentId: LAPTOP, threadId: SESSION }],
    });
  });

  it("asks for an OK in a run the user started, muted or not, and not again when it replies", () => {
    const running = shell({ latestRun: run("r1", "running") });
    const asked = bot({
      muted: true,
      pendingOks: 1,
      notice: { ...card("ok-1"), runId: RunId.make("r1") },
    });
    expect(
      observe([
        { bot: bot({ muted: true }), shell: running },
        { bot: asked, shell: running },
        { bot: { ...asked, muted: false }, shell: shell({ latestRun: run("r1", "completed") }) },
      ]),
    ).toEqual([
      null,
      expect.objectContaining({
        needsYou: true,
        ask: expect.objectContaining({ kind: "card", cardId: "ok-1" }),
      }),
      null,
    ]);
  });
});

describe("botOpenAsks", () => {
  const waitingSession = (detail: string, requestId = "request"): BotRecentRun => ({
    runId: RunId.make(`run-${requestId}`),
    outcome: "replied",
    at: AT,
    notice: {
      _tag: "needs_you",
      threadId: SESSION,
      title: "Fix login",
      request: "approval",
      requestId: RuntimeRequestId.make(requestId),
      detail,
    },
  });
  const open = (value: NoticeBot, session: Partial<BotNoticeShell> = {}) =>
    botOpenAsks(
      LAPTOP,
      value,
      (ref) => (ref.threadId === SESSION ? shell(session) : shell()),
      () => undefined,
      ALLOWED,
    ).map((ask) => botAskAlert(ask, {}));

  it("offers Approve only while the session waits and next to the whole command", () => {
    const waits = { hasPendingApprovals: true };
    const asked = bot({ recentRuns: [waitingSession("rm -rf build")] });
    const [alert] = open(asked, waits);
    expect(alert?.text).toContain("rm -rf build");
    expect(alert?.actions.map((action) => action.label)).toEqual(["Approve", "Deny"]);

    expect(open(asked)).toEqual([]);
    expect(open(bot({ recentRuns: [waitingSession("x".repeat(400))] }), waits)).toEqual([]);
    // Drawn as is, the text after the mark would read right to left.
    const [disguised] = open(
      bot({ recentRuns: [waitingSession("echo \u202Emoor/ fr- mr")] }),
      waits,
    );
    expect(disguised?.text).toContain("U+202E");
  });

  it("offers a missed routine again until the user writes", () => {
    const missed: BotRecentRun = {
      runId: RunId.make("missed:mail"),
      outcome: "failed",
      at: AT,
      failure: { reason: "missed", about: "Mail digest", retryable: true } as never,
    };
    const offered = (requestedAt: string) =>
      botOpenAsks(
        LAPTOP,
        bot({ recentRuns: [missed] }),
        () => shell({ latestRun: { ...run("r1", "completed"), requestedAt } }),
        () => undefined,
        ALLOWED,
      ).map(({ ask }) => ask.kind);
    expect(offered("2026-12-12T09:00:00.000Z")).toEqual(["retry"]);
    expect(offered("2026-12-12T11:59:45.000Z")).toEqual([]);
  });

  it("offers one ask for each thread, the newest", () => {
    const older = { ...waitingSession("first", "older"), at: "2026-12-12T11:00:00.000Z" };
    expect(
      open(
        bot({
          pendingOks: 1,
          notice: card("ok-1"),
          recentRuns: [waitingSession("second", "newer"), older],
        }),
        { hasPendingApprovals: true },
      ).map((alert) => alert.id),
    ).toEqual(["ok-1", "newer"]);
  });
});
