import { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRecentRun } from "@t3tools/contracts/bot";
import { describe, expect, it } from "vite-plus/test";

import {
  type BotNoticeMemory,
  type BotNoticeShell,
  observeBotForNotice,
} from "./botInAppNotices.logic.ts";

const BOT_THREAD = ThreadId.make("bot-thread");
const NOW = Date.parse("2026-12-12T12:00:00.000Z");

const bot = (recentRuns: ReadonlyArray<BotRecentRun> = []) => ({
  threadId: BOT_THREAD,
  recentRuns,
  muted: false,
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
});

/** Feeds each step to the observer in order, returning what each announced. */
function observe(
  steps: ReadonlyArray<{
    readonly bot: ReturnType<typeof bot>;
    readonly shell: BotNoticeShell | null;
  }>,
) {
  let memory: BotNoticeMemory | undefined;
  return steps.map((step) => {
    const next = observeBotForNotice(memory, step.bot, step.shell, NOW);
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
      { notice: null, needsYou: false, openThreadId: BOT_THREAD, threadIds: [BOT_THREAD] },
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
    const session = ThreadId.make("session");
    const goalMet = {
      runId: RunId.make("r1"),
      outcome: "replied",
      at: "2026-12-12T11:59:30.000Z",
      notice: { _tag: "goal_met", threadId: session, title: "Fix login" },
    } as const;
    const [, announcement] = observe([
      { bot: bot([{ ...goalMet, outcome: "running" }]), shell: shell() },
      { bot: bot([goalMet]), shell: shell() },
    ]);
    expect(announcement).toMatchObject({
      openThreadId: BOT_THREAD,
      threadIds: [BOT_THREAD, session],
    });
  });

  it("keeps a muted bot's reply quiet, but not a request in its chat", () => {
    const muted = { ...bot(), muted: true };
    expect(
      observe([
        { bot: muted, shell: shell({ latestRun: run("r1", "running") }) },
        { bot: muted, shell: shell({ latestRun: run("r1", "completed") }) },
        { bot: muted, shell: shell({ hasPendingUserInput: true, pendingUserInputAt: "t1" }) },
      ]),
    ).toEqual([null, null, expect.objectContaining({ needsYou: true })]);
  });
});
