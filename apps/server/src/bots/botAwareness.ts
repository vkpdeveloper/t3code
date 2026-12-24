import type { Bot, BotRecentRun } from "@t3tools/contracts/bot";
import type { OrchestrationV2ThreadShell } from "@t3tools/contracts/orchestrationV2";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";
import {
  botMessagePreview,
  type BotNotification,
  botNoticeNotification,
  botNotificationReason,
  botRunNotification,
  inBotQuietHours,
} from "@t3tools/shared/botNotifications";
import * as DateTime from "effect/DateTime";

// The relay cuts titles and bodies at 120 characters, so more would only cost wire bytes.
const REPLY_PREVIEW_MAX_LENGTH = 120;

/** What the activity feed needs to know about a bot's thread. */
export interface BotAwareness {
  readonly name: string;
  readonly muted: boolean;
  /** The thread's latest run ended in the bot's quiet hours. */
  readonly quiet: boolean;
  /** How the bot logged the thread's latest run, when a routine, webhook or bot started it. */
  readonly unattended: Pick<BotRecentRun, "outcome" | "notice" | "failure"> | undefined;
  /** News the latest run does not carry: a request it made of the user, or anything after it. */
  readonly news: BotNews | null;
  /** The first line of the latest run's reply, once it finished. */
  readonly reply: string | null;
}

export interface BotNews {
  readonly at: string;
  readonly notification: BotNotification;
}

/** The newest thing a bot has to say that its thread's latest run does not say for it. */
export function botNews(
  bot: Pick<Bot, "recentRuns" | "notice" | "muted" | "quietHours">,
  thread: Pick<OrchestrationV2ThreadShell, "latestRunId" | "latestRunCompletedAt">,
): BotNews | null {
  const endedMs =
    thread.latestRunCompletedAt == null ? 0 : DateTime.toEpochMillis(thread.latestRunCompletedAt);
  const news: Array<BotNews> = [];
  // Phones drop old alerts, so news from a long run counts from when the run ended.
  const add = (at: string, notification: BotNotification | null) => {
    if (notification === null) return;
    const atMs = Math.max(Date.parse(at), endedMs);
    news.push({ at: DateTime.formatIso(DateTime.makeUnsafe(atMs)), notification });
  };
  // `running` while the thread rests: the run log is written just after the run ends.
  const latest = bot.recentRuns.find((run) => run.runId === thread.latestRunId);
  if (latest?.notice?._tag === "needs_you" && latest.notice.request === "card")
    add(latest.at, botRunNotification({ ...latest, outcome: "replied" }, bot.muted));
  const { notice } = bot;
  if (
    notice !== undefined &&
    (Date.parse(notice.at) > endedMs || (notice.runId ?? null) === thread.latestRunId)
  )
    add(notice.at, botNoticeNotification(bot, bot.muted));
  // A routine the machine was off for left no run in the thread.
  const missed = bot.recentRuns.find((run) => run.failure?.reason === "missed");
  if (missed !== undefined && Date.parse(missed.at) > endedMs) {
    const silent = bot.muted || inBotQuietHours(bot.quietHours, Date.parse(missed.at));
    add(missed.at, botRunNotification(missed, silent));
  }
  return news.toSorted((left, right) => right.at.localeCompare(left.at))[0] ?? null;
}

export const botReplyPreview = (text: string): string | null =>
  botMessagePreview(text, REPLY_PREVIEW_MAX_LENGTH);

/**
 * A bot thread's state on phones, decided by `botRunNotification` as web and desktop decide it.
 * A run nobody asked for stays hidden until it settles. A session that needs the user links to
 * that session, which is how Android tells it apart. A mute and quiet hours silence the bot's
 * messages, never what needs the user.
 */
export function botAwarenessState(
  state: RelayAgentActivityState | null,
  bot: BotAwareness,
): RelayAgentActivityState | null {
  if (state === null) return null;
  const named = { ...state, threadTitle: bot.name };
  if (state.phase === "waiting_for_approval" || state.phase === "waiting_for_input") return named;
  const settled = state.phase === "completed" || state.phase === "failed";
  if (bot.news !== null && settled) {
    const { at, notification } = bot.news;
    const phase = notification.kind === "stopped" ? "failed" : "completed";
    return withNotification({ ...named, phase, updatedAt: at }, notification, null);
  }
  if (bot.unattended === undefined) {
    if (bot.quiet && settled) return null;
    if (state.phase === "failed") {
      return withBody(
        named,
        botNotificationReason({ kind: "stopped", reason: "failed", title: null }),
      );
    }
    if (state.phase !== "completed") return named;
    return bot.muted ? null : withBody(named, bot.reply);
  }
  if (!settled) return null;
  // `running` while settled: the run log is written just after the run ends, and the relay
  // holds a completion long enough to see it.
  const outcome =
    bot.unattended.outcome !== "running"
      ? bot.unattended.outcome
      : state.phase === "failed"
        ? "failed"
        : "replied";
  const notification = botRunNotification({ ...bot.unattended, outcome }, bot.muted || bot.quiet);
  return notification === null ? null : withNotification(named, notification, bot.reply);
}

function withNotification(
  state: RelayAgentActivityState,
  notification: BotNotification,
  reply: string | null,
): RelayAgentActivityState {
  const shown = withBody(state, botNotificationReason(notification) ?? reply);
  if (notification.kind !== "needs_you") return shown;
  const environmentId = notification.environmentId ?? state.environmentId;
  return {
    ...shown,
    deepLink: `/threads/${encodeURIComponent(environmentId)}/${encodeURIComponent(notification.threadId)}`,
  };
}

// Phones show `projectTitle` as the body, and a bot's project is always No project.
const withBody = (state: RelayAgentActivityState, body: string | null) =>
  body === null ? state : { ...state, projectTitle: body, detail: body };
