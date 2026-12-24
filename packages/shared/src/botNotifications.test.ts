import { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRecentRun } from "@t3tools/contracts/bot";
import { describe, expect, it } from "vite-plus/test";

import {
  botReplyExcerpt,
  botRunNotification,
  botRunOutcomes,
  inBotQuietHours,
  newBotNotification,
} from "./botNotifications.ts";

const at = "2026-12-09T10:00:00.000Z";
const session = ThreadId.make("thread-login");
const needsYou = {
  _tag: "needs_you",
  threadId: session,
  title: "Fix login",
  request: "approval",
} as const;
const run = (
  id: string,
  outcome: BotRecentRun["outcome"],
  notice?: BotRecentRun["notice"],
): BotRecentRun => ({
  runId: RunId.make(id),
  outcome,
  at,
  ...(notice === undefined ? {} : { notice }),
});

describe("botRunNotification", () => {
  it.each([
    { name: "a reply", run: run("r", "replied"), muted: false, kind: "spoke" },
    { name: "a quiet run", run: run("r", "stayed_quiet"), muted: false, kind: null },
    { name: "an answer for another bot", run: run("r", "answered"), muted: false, kind: null },
    { name: "a failed run", run: run("r", "failed"), muted: false, kind: "stopped" },
    { name: "a muted bot's reply", run: run("r", "replied"), muted: true, kind: null },
    { name: "a muted bot's failure", run: run("r", "failed"), muted: true, kind: null },
    {
      name: "a session the bot could not answer, muted",
      run: run("r", "replied", needsYou),
      muted: true,
      kind: "needs_you",
    },
    {
      name: "a session the bot answered itself",
      run: run("r", "stayed_quiet", needsYou),
      muted: false,
      kind: null,
    },
    ...(["stayed_quiet", "failed", "answered"] as const).map((outcome) => ({
      name: `an OK card from a run that ended as ${outcome}, muted`,
      run: run("r", outcome, { ...needsYou, request: "card" }),
      muted: true,
      kind: "needs_you",
    })),
    {
      name: "the daily cap's last run, quiet",
      run: run("r", "stayed_quiet", { _tag: "daily_limit" }),
      muted: false,
      kind: "stopped",
    },
    {
      name: "a goal met",
      run: run("r", "replied", { _tag: "goal_met", threadId: session, title: "PDF parser" }),
      muted: false,
      kind: "goal_met",
    },
  ] as const)("$name: $kind", (row) => {
    expect(botRunNotification(row.run, row.muted)?.kind ?? null).toBe(row.kind);
  });
});

describe("inBotQuietHours", () => {
  const night = { from: "22:00", to: "07:00", timeZone: "Europe/Berlin" };
  it.each([
    ["before they start", "2026-12-09T20:59:00Z", false],
    ["as they start", "2026-12-09T21:00:00Z", true],
    ["past midnight", "2026-12-10T02:00:00Z", true],
    ["as they end", "2026-12-10T06:00:00Z", false],
    ["an hour earlier in UTC on summer time", "2026-07-09T20:00:00Z", true],
    ["the morning the clocks go forward", "2026-03-29T04:59:00Z", true],
    ["their end that morning", "2026-03-29T05:00:00Z", false],
  ])("%s", (_, moment, quiet) => {
    expect(inBotQuietHours(night, Date.parse(moment))).toBe(quiet);
  });
});

describe("newBotNotification", () => {
  const bot = (recentRuns: ReadonlyArray<BotRecentRun>) => ({
    recentRuns,
    muted: false,
    quietHours: null,
  });

  it("lets only a request through during quiet hours", () => {
    const quiet = { from: "09:00", to: "11:00", timeZone: "UTC" };
    const found = (after: BotRecentRun) =>
      newBotNotification(botRunOutcomes(bot([])), { ...bot([after]), quietHours: quiet })
        ?.notification.kind ?? null;
    expect(found(run("a", "replied"))).toBeNull();
    expect(found(run("a", "failed"))).toBeNull();
    expect(found(run("a", "replied", needsYou))).toBe("needs_you");
  });

  it("announces the bot's own notice once", () => {
    const after = { ...bot([]), notice: { at, notice: needsYou } };
    expect(newBotNotification(botRunOutcomes(bot([])), after)?.notification.kind).toBe("needs_you");
    expect(newBotNotification(botRunOutcomes(after), after)).toBeNull();
  });

  it("does not replay runs for a bot seen for the first time", () => {
    expect(newBotNotification(undefined, bot([run("a", "replied")]))).toBeNull();
  });

  it("turns a burst into its most urgent run, and skips runs already settled", () => {
    const before = botRunOutcomes(
      bot([run("c", "running"), run("b", "running"), run("a", "replied")]),
    );
    const after = bot([run("c", "replied"), run("b", "replied", needsYou), run("a", "replied")]);
    expect(newBotNotification(before, after)).toEqual({
      runId: RunId.make("b"),
      notification: {
        kind: "needs_you",
        threadId: session,
        title: "Fix login",
        request: "approval",
      },
    });
    expect(newBotNotification(botRunOutcomes(after), after)).toBeNull();
  });
});

describe("botReplyExcerpt", () => {
  it("joins a reply's lines as plain text, without Markdown marks or code", () => {
    expect(
      botReplyExcerpt("**Done.** See [the PR](https://x.y).\n```\ncode\n```\n- tests pass", 80),
    ).toBe("Done. See the PR. tests pass");
    expect(botReplyExcerpt("one two three", 8)).toBe("one two…");
    expect(botReplyExcerpt("```\nonly code\n```", 80)).toBeNull();
  });
});
