import { EnvironmentId, RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRecentRun } from "@t3tools/contracts/bot";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";
import { notificationForActivity, statusForPhase } from "@t3tools/shared/agentActivity";
import { describe, expect, it } from "@effect/vitest";
import * as DateTime from "effect/DateTime";

import { type BotAwareness, botAwarenessState, botNews } from "./botAwareness.ts";

const state = (phase: RelayAgentActivityState["phase"]): RelayAgentActivityState => ({
  environmentId: EnvironmentId.make("env-1"),
  threadId: ThreadId.make("thread-bot"),
  projectTitle: "No project",
  threadTitle: "Old title",
  phase,
  headline: "Agent finished",
  modelTitle: "gpt-5",
  updatedAt: "2026-12-09T10:00:00.000Z",
  deepLink: "/env-1/thread-bot",
});

const run = (
  outcome: BotRecentRun["outcome"],
  notice?: BotRecentRun["notice"],
): BotAwareness["unattended"] => (notice === undefined ? { outcome } : { outcome, notice });

const bot = (patch: Partial<BotAwareness>): BotAwareness => ({
  name: "Scout",
  muted: false,
  quiet: false,
  unattended: run("replied"),
  news: null,
  reply: "The build is green again.",
  ...patch,
});

const session = ThreadId.make("thread-login");

// The phone's alert, as the relay builds it from the published state.
const alert = (published: RelayAgentActivityState | null) =>
  published === null
    ? null
    : (({ title, body, deepLink }) => ({ title, body, deepLink }))(
        notificationForActivity({ ...published, status: statusForPhase(published.phase) }),
      );

describe("botAwarenessState", () => {
  it("a replied unattended run alerts with the bot's name and the start of its reply", () => {
    expect(alert(botAwarenessState(state("completed"), bot({})))).toEqual({
      title: "Scout",
      body: "Done: The build is green again.",
      deepLink: "/env-1/thread-bot",
    });
  });

  it("a reply to the user's own message alerts with the start of the reply", () => {
    expect(alert(botAwarenessState(state("completed"), bot({ unattended: undefined })))).toEqual({
      title: "Scout",
      body: "Done: The build is green again.",
      deepLink: "/env-1/thread-bot",
    });
  });

  it.each([
    ["a quiet run", bot({ unattended: run("stayed_quiet") })],
    ["an answer for another bot", bot({ unattended: run("answered") })],
    ["a muted bot's reply", bot({ muted: true })],
    ["a muted bot's failure", bot({ muted: true, unattended: run("failed") })],
    ["a reply in quiet hours", bot({ quiet: true })],
    ["a failure in quiet hours", bot({ quiet: true, unattended: run("failed") })],
    ["a reply to the user in quiet hours", bot({ quiet: true, unattended: undefined })],
  ])("%s does not alert", (_label, awareness) => {
    expect(botAwarenessState(state("completed"), awareness)).toBeNull();
  });

  it("an unattended run stays off the phone until it settles", () => {
    expect(botAwarenessState(state("running"), bot({ unattended: run("running") }))).toBeNull();
  });

  it("a session that needs the user links to it, even from a muted bot in quiet hours", () => {
    const awareness = bot({
      muted: true,
      quiet: true,
      unattended: run("replied", {
        _tag: "needs_you",
        threadId: session,
        title: "Fix login",
        request: "approval",
      }),
    });
    expect(alert(botAwarenessState(state("completed"), awareness))).toEqual({
      title: "Scout",
      body: 'Done: Needs you: "Fix login" is waiting for approval',
      deepLink: "/threads/env-1/thread-login",
    });
  });

  it("a session the bot answered itself stays off the phone", () => {
    const notice = {
      _tag: "needs_you",
      threadId: session,
      title: "Fix login",
      request: "question",
    } as const;
    expect(
      botAwarenessState(state("completed"), bot({ unattended: run("stayed_quiet", notice) })),
    ).toBeNull();
  });

  it.each([
    [run("failed"), "failed", "Failed: Stopped: the run failed"],
    [run("running"), "failed", "Failed: Stopped: the run failed"],
    [
      run("stayed_quiet", { _tag: "daily_limit" }),
      "completed",
      "Done: Stopped: daily limit reached",
    ],
    [
      run("replied", { _tag: "goal_met", threadId: session, title: "PDF parser" }),
      "completed",
      'Done: Goal met in "PDF parser"',
    ],
  ] as const)("%o in a %s thread alerts with its reason", (unattended, phase, body) => {
    expect(alert(botAwarenessState(state(phase), bot({ unattended })))?.body).toBe(body);
  });

  it("a request for the user alerts under the bot's name, muted or not", () => {
    expect(
      botAwarenessState(
        state("waiting_for_input"),
        bot({ muted: true, unattended: run("running") }),
      )?.threadTitle,
    ).toBe("Scout");
  });
});

describe("botNews", () => {
  const night = { from: "22:00", to: "07:00", timeZone: "UTC" };
  const thread = {
    latestRunId: RunId.make("run-1"),
    latestRunCompletedAt: DateTime.makeUnsafe("2026-12-09T03:00:00.000Z"),
  };
  const asked = {
    _tag: "needs_you",
    threadId: ThreadId.make("thread-bot"),
    title: "Delete the old backups",
    request: "approval",
  } as const;
  const missed = (at: string): BotRecentRun => ({
    runId: RunId.make("missed:routine-1"),
    trigger: "routine",
    outcome: "failed",
    at,
    failure: { reason: "missed", message: "", about: "Morning mail", retryable: true },
  });

  it("a card from a run the user started and left alerts, muted and at night", () => {
    const news = botNews(
      {
        recentRuns: [],
        muted: true,
        quietHours: night,
        notice: { at: "2026-12-09T02:59:00.000Z", runId: RunId.make("run-1"), notice: asked },
      },
      thread,
    );
    expect(
      alert(
        botAwarenessState(state("completed"), bot({ quiet: true, unattended: undefined, news })),
      )?.deepLink,
    ).toBe("/threads/env-1/thread-bot");
  });

  it("the end of quiet hours alerts once for what waited, unless a later run ended", () => {
    const waited = {
      recentRuns: [],
      muted: false,
      quietHours: night,
      notice: { at: "2026-12-09T07:00:00.000Z", notice: { _tag: "waited" } },
    } as const;
    expect(
      alert(
        botAwarenessState(state("completed"), bot({ quiet: true, news: botNews(waited, thread) })),
      )?.body,
    ).toBe("Done: Has news from your quiet hours");
    expect(
      botNews(waited, {
        ...thread,
        latestRunCompletedAt: DateTime.makeUnsafe("2026-12-09T08:00:00.000Z"),
      }),
    ).toBeNull();
  });

  it("a missed routine alerts as failed by day and waits at night", () => {
    const of = (at: string) =>
      botNews({ recentRuns: [missed(at)], muted: false, quietHours: night }, thread);
    const awareness = bot({ news: of("2026-12-09T09:00:00.000Z") });
    expect(botAwarenessState(state("completed"), awareness)).toMatchObject({
      phase: "failed",
      projectTitle: "Morning mail did not run",
    });
    expect(of("2026-12-09T05:00:00.000Z")).toBeNull();
  });
});
