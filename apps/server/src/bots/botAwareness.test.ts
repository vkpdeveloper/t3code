import { EnvironmentId, ThreadId } from "@t3tools/contracts";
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

const bot = (patch: Partial<BotAwareness>): BotAwareness => ({
  name: "Scout",
  muted: false,
  unattended: "replied",
  reply: "The build is green again.",
  ...patch,
});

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
    ["a quiet run", bot({ unattended: "stayed_quiet" })],
    ["a failed run", bot({ unattended: "failed" })],
    ["an answer for another bot", bot({ unattended: "answered" })],
    ["a muted bot's reply", bot({ muted: true })],
  ])("%s does not alert", (_label, awareness) => {
    expect(botAwarenessState(state("completed"), awareness)).toBeNull();
  });

  it("an unattended run stays off the phone until it settles, and a failure stays off", () => {
    expect(botAwarenessState(state("running"), bot({ unattended: "running" }))).toBeNull();
    expect(botAwarenessState(state("failed"), bot({ unattended: "failed" }))).toBeNull();
  });

  it("a request for the user alerts under the bot's name, muted or not", () => {
    expect(
      botAwarenessState(state("waiting_for_input"), bot({ muted: true, unattended: "running" }))
        ?.threadTitle,
    ).toBe("Scout");
  });
});
