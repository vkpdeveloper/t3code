import type { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type {
  Bot,
  BotQuietHours,
  BotRecentRun,
  BotRunFailure,
  BotRunNotice,
} from "@t3tools/contracts/bot";

type NeedsYouNotice = Extract<BotRunNotice, { readonly _tag: "needs_you" }>;

/**
 * What one finished bot run tells the user, decided the same way on every surface: web and
 * desktop read it from the bot list, the server from the same runs for phones.
 */
export type BotNotification =
  /** It spoke up on its own; what it said is the notification. */
  | { readonly kind: "spoke" }
  /** A watched session waits on something the bot may not give. Opens that session. */
  | ({ readonly kind: "needs_you" } & Omit<NeedsYouNotice, "_tag">)
  | { readonly kind: "goal_met"; readonly threadId: ThreadId; readonly title: string }
  | {
      readonly kind: "stopped";
      readonly reason: "failed" | "daily_limit" | "follow_up_limit";
      /** The session a follow-up limit stopped. */
      readonly title: string | null;
      /** Why it failed, from servers that say. */
      readonly failure?: BotRunFailure;
    }
  /** Quiet hours ended with something in its chat the user has not seen. */
  | { readonly kind: "waited" };

export type BotNotificationKind = BotNotification["kind"];

// Providers name a missing sign-in only in their words.
const SIGNED_OUT =
  /\b401\b|unauthori[sz]ed|unauthenticated|could not authenticate|authentication required|not (?:logged|signed) in|^sign in to |(?:log|sign) ?in again|\/login\b|(?:token|session|credentials?) (?:has |have |is |are )?expired|invalid api key/iu;

/** Why a run ended as failed, from what its provider reported. */
export function botFailureReason(
  failureClass: string | null | undefined,
  message: string,
): Exclude<BotRunFailure["reason"], "missed"> {
  if (failureClass === "usage_limit") return "usage_limit";
  if (SIGNED_OUT.test(message)) return "sign_in";
  return failureClass === "transport_error" ? "stopped" : "provider";
}

/**
 * Whether a moment falls in the bot's quiet hours, by the clock in their time zone. A zone this
 * device does not know counts as no quiet hours, so nothing goes missing.
 */
export function inBotQuietHours(
  quietHours: BotQuietHours | null | undefined,
  atMs: number,
): boolean {
  if (quietHours == null || !Number.isFinite(atMs)) return false;
  let time: string;
  try {
    time = new Intl.DateTimeFormat("en-GB", {
      timeZone: quietHours.timeZone,
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).format(atMs);
  } catch {
    return false;
  }
  const { from, to } = quietHours;
  return from <= to ? time >= from && time < to : time >= from || time < to;
}

const needsYou = ({ _tag, ...notice }: NeedsYouNotice): BotNotification => ({
  kind: "needs_you",
  ...notice,
});

/**
 * Quiet runs, answers for another bot and runs the user stopped say nothing. `muted` (a mute, or
 * quiet hours when it finished) silences everything but what needs the user. An OK card waits on
 * them however its run ended; a bot that answered a session itself stays quiet.
 */
export function botRunNotification(
  run: Pick<BotRecentRun, "outcome" | "notice" | "failure">,
  muted: boolean,
): BotNotification | null {
  const { outcome, notice } = run;
  if (outcome === "running") return null;
  if (notice?._tag === "needs_you" && (outcome === "replied" || notice.request === "card"))
    return needsYou(notice);
  if (outcome === "answered" || muted) return null;
  if (outcome === "failed") {
    const { failure } = run;
    if (failure?.byUser === true) return null;
    return {
      kind: "stopped",
      reason: "failed",
      title: null,
      ...(failure === undefined ? {} : { failure }),
    };
  }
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

/**
 * Whether the reply to something the user asked in the bot's chat notifies: not from a muted bot,
 * in its quiet hours, or when the run already told the user that it needs them.
 */
export function botReplyNotifies(
  bot: Pick<Bot, "recentRuns" | "muted" | "quietHours" | "notice">,
  run: { readonly runId: RunId | null; readonly completedAtMs: number | null },
): boolean {
  return (
    !bot.muted &&
    !isUnattendedBotRun(bot, run.runId) &&
    !(run.runId !== null && bot.notice?.runId === run.runId) &&
    !(run.completedAtMs !== null && inBotQuietHours(bot.quietHours, run.completedAtMs))
  );
}

/** What a client last saw of a bot, to tell its news from what was there. */
export interface BotRunOutcomes {
  readonly runs: ReadonlyMap<RunId, BotRecentRun["outcome"]>;
  readonly noticeAt: string | null;
}

export function botRunOutcomes(bot: Pick<Bot, "recentRuns" | "notice">): BotRunOutcomes {
  return {
    runs: new Map(bot.recentRuns.map((run) => [run.runId, run.outcome])),
    noticeAt: bot.notice?.at ?? null,
  };
}

const URGENCY: ReadonlyArray<BotNotificationKind> = [
  "needs_you",
  "stopped",
  "goal_met",
  "spoke",
  "waited",
];

/** What the bot's own notice tells the user; its quiet hours ended before a `waited` one. */
export function botNoticeNotification(
  { notice }: Pick<Bot, "notice">,
  muted: boolean,
): BotNotification | null {
  if (notice?.notice._tag === "needs_you") return needsYou(notice.notice);
  return notice?.notice._tag === "waited" && !muted ? { kind: "waited" } : null;
}

/**
 * The one notification for what is new since `previous`: the most urgent, then the newest, so a
 * burst never stacks. A bot seen for the first time has nothing new, so reconnecting or opening
 * the app does not replay old runs. `runId` is null when no run of its own carries the news.
 */
export function newBotNotification(
  previous: BotRunOutcomes | undefined,
  bot: Pick<Bot, "recentRuns" | "muted" | "quietHours" | "notice">,
): { readonly runId: RunId | null; readonly notification: BotNotification } | null {
  if (previous === undefined) return null;
  const notice =
    bot.notice !== undefined && bot.notice.at !== previous.noticeAt
      ? botNoticeNotification(bot, bot.muted)
      : null;
  let best: { readonly runId: RunId | null; readonly notification: BotNotification } | null =
    notice === null ? null : { runId: bot.notice?.runId ?? null, notification: notice };
  // Newest first, so the first of a kind is the newest.
  for (const run of bot.recentRuns) {
    const before = previous.runs.get(run.runId);
    if (before !== undefined && before !== "running") continue;
    const notification = botRunNotification(
      run,
      bot.muted || inBotQuietHours(bot.quietHours, Date.parse(run.at)),
    );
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
      // Android tells what needs the user from an ordinary message by these first words.
      return notification.detail !== undefined
        ? `Needs you: "${notification.title}": ${notification.detail.replaceAll(/\s+/gu, " ")}`
        : notification.request === "approval"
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
          : failureReason(notification.failure);
    case "waited":
      return "Has news from your quiet hours";
  }
}

const failureReason = (failure: BotRunFailure | undefined): string => {
  switch (failure?.reason) {
    case "usage_limit":
      return "Out of usage";
    case "sign_in":
      return "Signed out";
    case "stopped":
      return "It was cut off";
    case "missed":
      return failure.about === undefined ? "A routine did not run" : `${failure.about} did not run`;
    case "provider":
      return "Something broke";
    case undefined:
      return "Stopped: the run failed";
  }
};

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
