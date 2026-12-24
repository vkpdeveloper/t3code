import type { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotRecentRun, BotWaitingRequest } from "@t3tools/contracts/bot";

/**
 * What one finished bot run tells the user, decided the same way on every surface: web and
 * desktop read it from the bot list, the server from the same runs for phones.
 */
export type BotNotification =
  /** It spoke up on its own; what it said is the notification. */
  | { readonly kind: "spoke" }
  /** A watched session waits on something the bot may not give. Opens that session. */
  | {
      readonly kind: "needs_you";
      readonly threadId: ThreadId;
      readonly title: string;
      readonly request: BotWaitingRequest;
    }
  | { readonly kind: "goal_met"; readonly threadId: ThreadId; readonly title: string }
  | {
      readonly kind: "stopped";
      readonly reason: "failed" | "daily_limit" | "follow_up_limit";
      /** The session a follow-up limit stopped. */
      readonly title: string | null;
    };

export type BotNotificationKind = BotNotification["kind"];

/**
 * Quiet runs and answers for another bot say nothing. A mute silences everything but a session
 * that needs the user, and a bot that answered such a session itself stays quiet.
 */
export function botRunNotification(
  run: Pick<BotRecentRun, "outcome" | "notice">,
  muted: boolean,
): BotNotification | null {
  const { outcome, notice } = run;
  if (outcome === "running" || outcome === "answered") return null;
  if (notice?._tag === "needs_you" && outcome === "replied") {
    return {
      kind: "needs_you",
      threadId: notice.threadId,
      title: notice.title,
      request: notice.request,
    };
  }
  if (muted) return null;
  if (outcome === "failed") return { kind: "stopped", reason: "failed", title: null };
  switch (notice?._tag) {
    case "daily_limit":
      return { kind: "stopped", reason: "daily_limit", title: null };
    case "follow_up_limit":
      return { kind: "stopped", reason: "follow_up_limit", title: notice.title };
    case "goal_met":
      return { kind: "goal_met", threadId: notice.threadId, title: notice.title };
    default:
      return outcome === "replied" ? { kind: "spoke" } : null;
  }
}

/**
 * The threads a bot's notification is about: its own chat, and the session it names. With
 * either one open in front of the user, the news is already on screen.
 */
export function botNotificationThreadIds(
  botThreadId: ThreadId,
  notification: BotNotification | null,
): ReadonlyArray<ThreadId> {
  return notification !== null && "threadId" in notification
    ? [botThreadId, notification.threadId]
    : [botThreadId];
}

/** A routine, webhook, page press or other bot started the thread's latest run, not the user. */
export function isUnattendedBotRun(bot: Pick<Bot, "recentRuns">, latestRunId: RunId | null) {
  return latestRunId !== null && bot.recentRuns.some((run) => run.runId === latestRunId);
}

export type BotRunOutcomes = ReadonlyMap<RunId, BotRecentRun["outcome"]>;

export function botRunOutcomes(bot: Pick<Bot, "recentRuns">): BotRunOutcomes {
  return new Map(bot.recentRuns.map((run) => [run.runId, run.outcome]));
}

const URGENCY: ReadonlyArray<BotNotificationKind> = ["needs_you", "stopped", "goal_met", "spoke"];

/**
 * The one notification for the runs that finished since `previous`: the most urgent, then the
 * newest, so a burst never stacks. A bot seen for the first time has nothing new, so
 * reconnecting or opening the app does not replay old runs.
 */
export function newBotNotification(
  previous: BotRunOutcomes | undefined,
  bot: Pick<Bot, "recentRuns" | "muted">,
): { readonly runId: RunId; readonly notification: BotNotification } | null {
  if (previous === undefined) return null;
  let best: { readonly runId: RunId; readonly notification: BotNotification } | null = null;
  // Newest first, so the first of a kind is the newest.
  for (const run of bot.recentRuns) {
    const before = previous.get(run.runId);
    if (before !== undefined && before !== "running") continue;
    const notification = botRunNotification(run, bot.muted);
    if (notification === null) continue;
    if (
      best === null ||
      URGENCY.indexOf(notification.kind) < URGENCY.indexOf(best.notification.kind)
    ) {
      best = { runId: run.runId, notification };
    }
  }
  return best;
}

/**
 * The notification's text in English, for the server's phone alerts; clients translate with
 * `botNotificationsCopy`. Null when what the bot said is the text.
 */
export function botNotificationReason(notification: BotNotification): string | null {
  switch (notification.kind) {
    case "spoke":
      return null;
    case "needs_you":
      return notification.request === "approval"
        ? `Needs you: "${notification.title}" is waiting for approval`
        : notification.request === "question"
          ? `Needs you: "${notification.title}" has a question`
          : `Needs you: "${notification.title}" is waiting for you`;
    case "goal_met":
      return `Goal met in "${notification.title}"`;
    case "stopped":
      return notification.reason === "daily_limit"
        ? "Stopped: daily limit reached"
        : notification.reason === "follow_up_limit"
          ? `Stopped: follow-up limit reached on "${notification.title ?? ""}"`
          : "Stopped: the run failed";
  }
}

/** The first line of a bot's message as plain text, as a notification shows it. */
export function botMessagePreview(text: string, maxLength: number): string | null {
  const line = plainLines(text)[0];
  return line === undefined ? null : clip(line, maxLength);
}

/** Each non-empty line of a message with its Markdown marks and code blocks removed. */
const plainLines = (text: string) =>
  text
    .replaceAll(/```[\s\S]*?```/g, "\n")
    .split("\n")
    .map((line) =>
      line
        .replace(/^\s*(?:#{1,6}\s+|>\s*|[-*+]\s+|\d+[.)]\s+)/, "")
        .replaceAll(/\[([^\]]*)\]\([^)]*\)/g, "$1")
        .replaceAll(/(\*\*|__|`)/g, "")
        .replaceAll(/\s+/g, " ")
        .trim(),
    )
    .filter((line) => line !== "");

const clip = (text: string, maxLength: number) =>
  text.length <= maxLength ? text : `${text.slice(0, maxLength - 1).trimEnd()}…`;

/** A bot's whole message as one plain-text run, cut to `maxLength`, for its notification card. */
export function botReplyExcerpt(text: string, maxLength: number): string | null {
  const lines = plainLines(text);
  return lines.length === 0 ? null : clip(lines.join(" "), maxLength);
}
