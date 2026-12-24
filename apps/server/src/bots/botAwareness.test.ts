import { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRecentRun } from "@t3tools/contracts/bot";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";
import { notificationForActivity, statusForPhase } from "@t3tools/shared/agentActivity";
import { describe, expect, it } from "@effect/vitest";

import { type BotAwareness, botAwarenessState } from "./botAwareness.ts";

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
  unattended: run("replied"),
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
  ])("%s does not alert", (_label, awareness) => {
    expect(botAwarenessState(state("completed"), awareness)).toBeNull();
  });

  it("an unattended run stays off the phone until it settles", () => {
    expect(botAwarenessState(state("running"), bot({ unattended: run("running") }))).toBeNull();
  });

  it("a session that needs the user links to it, even from a muted bot", () => {
    const awareness = bot({
      muted: true,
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
