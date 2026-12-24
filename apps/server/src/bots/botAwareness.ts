import type { BotRecentRun } from "@t3tools/contracts/bot";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";
import {
  botMessagePreview,
  botNotificationReason,
  botRunNotification,
} from "@t3tools/shared/botNotifications";

// The relay cuts titles and bodies at 120 characters, so more would only cost wire bytes.
const REPLY_PREVIEW_MAX_LENGTH = 120;

/** What the activity feed needs to know about a bot's thread. */
export interface BotAwareness {
  readonly name: string;
  readonly muted: boolean;
  /** How the bot logged the thread's latest run, when a routine, webhook or bot started it. */
  readonly unattended: Pick<BotRecentRun, "outcome" | "notice"> | undefined;
  /** The first line of the latest run's reply, once it finished. */
  readonly reply: string | null;
}

export const botReplyPreview = (text: string): string | null =>
  botMessagePreview(text, REPLY_PREVIEW_MAX_LENGTH);

/**
 * A bot thread's state on phones, decided by `botRunNotification` as web and desktop decide it.
 * A run nobody asked for stays hidden until it settles, then alerts under the bot's name with
 * what it said or why it matters. A session that needs the user links to that session, which is
 * how Android tells it apart. A mute silences the bot's messages, never what needs the user.
 */
export function botAwarenessState(
  state: RelayAgentActivityState | null,
  bot: BotAwareness,
): RelayAgentActivityState | null {
  if (state === null) return null;
  const named = { ...state, threadTitle: bot.name };
  if (state.phase === "waiting_for_approval" || state.phase === "waiting_for_input") return named;
  if (bot.unattended === undefined) {
    if (state.phase === "failed") {
      return withBody(
        named,
        botNotificationReason({ kind: "stopped", reason: "failed", title: null }),
      );
    }
    if (state.phase !== "completed") return named;
    return bot.muted ? null : withBody(named, bot.reply);
  }
  if (state.phase !== "completed" && state.phase !== "failed") return null;
  // `running` while settled: the run log is written just after the run ends, and the relay
  // holds a completion long enough to see it.
  const outcome =
    bot.unattended.outcome !== "running"
      ? bot.unattended.outcome
      : state.phase === "failed"
        ? "failed"
        : "replied";
  const notification = botRunNotification({ ...bot.unattended, outcome }, bot.muted);
  if (notification === null) return null;
  const reason = botNotificationReason(notification);
  if (notification.kind !== "needs_you") return withBody(named, reason ?? bot.reply);
  return {
    ...withBody(named, reason),
    deepLink: `/threads/${encodeURIComponent(state.environmentId)}/${encodeURIComponent(notification.threadId)}`,
  };
}

// Phones show `projectTitle` as the body, and a bot's project is always No project.
const withBody = (state: RelayAgentActivityState, body: string | null) =>
  body === null ? state : { ...state, projectTitle: body, detail: body };
