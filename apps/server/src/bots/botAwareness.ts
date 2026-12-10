import type { BotRecentRun } from "@t3tools/contracts";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";

// The relay cuts titles and bodies at 120 characters, so more would only cost wire bytes.
const REPLY_PREVIEW_MAX_LENGTH = 120;

/** What the activity feed needs to know about a bot's thread. */
export interface BotAwareness {
  readonly name: string;
  readonly muted: boolean;
  /** How the bot logged the thread's latest run, when a routine, webhook or bot started it. */
  readonly unattended: BotRecentRun["outcome"] | undefined;
  /** The start of the latest run's reply, once it finished. */
  readonly reply: string | null;
}

export const botReplyPreview = (text: string): string | null => {
  const flat = text.replaceAll(/\s+/g, " ").trim();
  if (flat === "") return null;
  return flat.length <= REPLY_PREVIEW_MAX_LENGTH
    ? flat
    : `${flat.slice(0, REPLY_PREVIEW_MAX_LENGTH - 1).trimEnd()}…`;
};

/**
 * A bot thread's state on phones. A run nobody asked for stays hidden until it replies, and only a
 * reply alerts, under the bot's name with the start of what it said; quiet, failed and answered
 * runs never do. A reply to the user's own message shows its start too. A mute silences the bot's
 * messages, never its requests for the user.
 */
export function botAwarenessState(
  state: RelayAgentActivityState | null,
  bot: BotAwareness,
): RelayAgentActivityState | null {
  if (state === null) return null;
  const named = { ...state, threadTitle: bot.name };
  if (state.phase === "waiting_for_approval" || state.phase === "waiting_for_input") return named;
  if (bot.unattended === undefined) {
    if (state.phase !== "completed") return named;
    return bot.muted ? null : withReply(named, bot.reply);
  }
  // `running` while completed: the run log is written just after the run ends, and the relay
  // holds a completion long enough to see it.
  if (
    state.phase !== "completed" ||
    bot.muted ||
    (bot.unattended !== "running" && bot.unattended !== "replied")
  ) {
    return null;
  }
  return withReply(named, bot.reply);
}

// Phones show `projectTitle` as the body, and a bot's project is always No project.
const withReply = (state: RelayAgentActivityState, reply: string | null) =>
  reply === null ? state : { ...state, projectTitle: reply, detail: reply };
