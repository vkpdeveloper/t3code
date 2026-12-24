import type { RunId } from "@t3tools/contracts/baseSchemas";
import {
  type Bot,
  BOT_REPLY_CHOICES_MAX,
  type BotRecentRun,
  type BotRunFailure,
} from "@t3tools/contracts/bot";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import type { OrchestrationMessageContext } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { OrchestrationV2TurnItem } from "@t3tools/contracts/orchestrationV2";
import { botFailureReason, botReplyExcerpt } from "@t3tools/shared/botNotifications";
import * as DateTime from "effect/DateTime";

import type { BotSessionState } from "./state/botStatus.ts";
import type { ThreadRuntimeSummary } from "./state/models.ts";
import { resolveUserMessagePresentation } from "./userMessage.ts";

/** A row a bot's chat shows between its messages. Kinds only: each client words them. */
export type BotChatExtra = {
  readonly id: string;
  readonly createdAt: string;
} & (
  | {
      /** A run of its own that failed; a reply to the user that failed is the client's row. */
      readonly kind: "run-failed";
      readonly runId: RunId;
      readonly trigger: BotRecentRun["trigger"] | null;
      /** Null from an older server. */
      readonly failure: BotRunFailure | null;
      readonly canRetry: boolean;
    }
  | {
      readonly kind: "session-ended";
      readonly ref: ScopedThreadRef;
      readonly title: string;
      readonly outcome: "done" | "failed";
      readonly tookMs: number | null;
    }
  | { readonly kind: "stopped-by-you"; readonly runId: RunId }
  | { readonly kind: "new" }
);

type BotChatStopItem = Pick<OrchestrationV2TurnItem, "type" | "runId" | "updatedAt"> & {
  readonly stoppedBy?: unknown;
};

interface BotChatMessage {
  readonly createdAt: string;
  readonly role: string;
  readonly runId: RunId | null;
}

function tookMs(startedAt: string | null, endedAt: string): number | null {
  if (startedAt === null) return null;
  const ms = Date.parse(endedAt) - Date.parse(startedAt);
  return Number.isFinite(ms) && ms >= 0 ? ms : null;
}

// "New" goes above what it marks, so it leads at the same moment.
const byTime = (left: BotChatExtra, right: BotChatExtra) =>
  left.createdAt === right.createdAt
    ? Number(right.kind === "new") - Number(left.kind === "new")
    : left.createdAt < right.createdAt
      ? -1
      : 1;

/** What a bot's chat tells beside its messages, oldest first; `placeBotChatExtras` merges it. */
export function botChatExtras(input: {
  readonly recentRuns: ReadonlyArray<BotRecentRun>;
  readonly sessions: ReadonlyArray<
    Pick<BotSessionState, "ref" | "title" | "status" | "runStartedAt" | "runEndedAt">
  >;
  /** The bot's thread, whose items say which runs the user stopped. */
  readonly turnItems: ReadonlyArray<{ readonly item: BotChatStopItem }>;
  /** The messages shown, oldest first. */
  readonly messages: ReadonlyArray<BotChatMessage>;
  /** Nothing older shows: when the chat began, or its first loaded message with more to load. */
  readonly since: string | null;
  /** The last visit before this chat was opened, and when it was; null shows no "New". */
  readonly opened: { readonly lastVisitedAt: string; readonly at: string } | null;
  readonly canRetryRuns: boolean;
}): ReadonlyArray<BotChatExtra> {
  const { messages, since } = input;
  const extras: BotChatExtra[] = [];
  const userRunIds = new Set(
    messages.flatMap((message) =>
      message.role === "user" && message.runId !== null ? [message.runId] : [],
    ),
  );
  let newerFailure: { readonly at: string; readonly cause: string } | null = null;
  // Newest first, so a routine that keeps failing shows its latest failure.
  for (const run of input.recentRuns) {
    if (run.outcome !== "failed" || userRunIds.has(run.runId)) continue;
    const failure = run.failure ?? null;
    // The stop itself is a row.
    if (failure?.byUser === true) continue;
    const cause = [run.trigger, failure?.reason, failure?.about].join("\n");
    const newer = newerFailure;
    const repeated =
      newer?.cause === cause &&
      !messages.some((message) => message.createdAt > run.at && message.createdAt < newer.at);
    newerFailure = { at: run.at, cause };
    if (repeated) continue;
    extras.push({
      kind: "run-failed",
      id: `bot-run-failed:${run.runId}`,
      createdAt: run.at,
      runId: run.runId,
      trigger: run.trigger ?? null,
      failure,
      canRetry: input.canRetryRuns && failure?.retryable === true,
    });
  }
  for (const session of input.sessions) {
    if ((session.status !== "done" && session.status !== "failed") || session.runEndedAt === null) {
      continue;
    }
    extras.push({
      kind: "session-ended",
      id: `bot-session-ended:${session.ref.environmentId}:${session.ref.threadId}`,
      createdAt: session.runEndedAt,
      ref: session.ref,
      title: session.title,
      outcome: session.status,
      tookMs: tookMs(session.runStartedAt, session.runEndedAt),
    });
  }
  const stopped = new Set<RunId>();
  for (const { item } of input.turnItems) {
    // Another thread's agent can stop a run too; that is not the user's doing.
    if (item.type !== "run_interrupt_request" || item.stoppedBy !== undefined) continue;
    if (item.runId === null || stopped.has(item.runId)) continue;
    stopped.add(item.runId);
    extras.push({
      kind: "stopped-by-you",
      id: `bot-stopped:${item.runId}`,
      createdAt: DateTime.formatIso(item.updatedAt),
      runId: item.runId,
    });
  }
  const shown = extras.filter((extra) => since === null || extra.createdAt >= since);
  const newAt = firstNewAt(messages, shown, input.opened);
  if (newAt !== null) shown.push({ kind: "new", id: "bot-new", createdAt: newAt });
  return shown.sort(byTime);
}

/**
 * Where "New" goes: above the first message or failure from between the last visit and this one.
 * What comes in while the chat is open is read as it comes.
 */
function firstNewAt(
  messages: ReadonlyArray<BotChatMessage>,
  extras: ReadonlyArray<BotChatExtra>,
  opened: { readonly lastVisitedAt: string; readonly at: string } | null,
): string | null {
  if (opened === null) return null;
  const isNew = (createdAt: string) => createdAt > opened.lastVisitedAt && createdAt <= opened.at;
  const message = messages.find((candidate) => isNew(candidate.createdAt));
  const failure = extras
    .filter((extra) => extra.kind === "run-failed" && isNew(extra.createdAt))
    .reduce<string | null>(
      (first, { createdAt }) => (first === null || createdAt < first ? createdAt : first),
      null,
    );
  if (message === undefined || (failure !== null && failure < message.createdAt)) return failure;
  // The user wrote here since, on another device: they have read what came before.
  return message.role === "user" ? null : message.createdAt;
}

/**
 * `rows` with the extras between them by time. Leave out rows that stay at the end, such as what
 * the bot does now, and add them after.
 */
export function placeBotChatExtras<Row extends { readonly createdAt: string }, Extra>(
  rows: ReadonlyArray<Row>,
  extras: ReadonlyArray<BotChatExtra>,
  toRow: (extra: BotChatExtra) => Extra,
): ReadonlyArray<Row | Extra> {
  if (extras.length === 0) return rows;
  const placed: Array<Row | Extra> = [];
  let next = 0;
  for (const row of rows) {
    for (let extra = extras[next]; extra !== undefined; extra = extras[next]) {
      // A row without a time belongs to the one above it.
      if (row.createdAt === "" || extra.createdAt > row.createdAt) break;
      if (extra.createdAt === row.createdAt && extra.kind !== "new") break;
      placed.push(toRow(extra));
      next += 1;
    }
    placed.push(row);
  }
  for (const extra of extras.slice(next)) placed.push(toRow(extra));
  return placed;
}

/**
 * The user's own message to send again as it was, with its attachments, quote and references.
 * Null for a message somebody else wrote.
 */
export function botRetryMessage(
  message: Parameters<typeof resolveUserMessagePresentation>[0] & {
    readonly attachments?: ReadonlyArray<ChatAttachment> | undefined;
    readonly context?: OrchestrationMessageContext | undefined;
  },
): {
  readonly text: string;
  readonly attachments: ReadonlyArray<ChatAttachment>;
  readonly context?: OrchestrationMessageContext;
} | null {
  if (message.role !== "user") return null;
  if (resolveUserMessagePresentation(message).attribution !== null) return null;
  const attachments = message.attachments ?? [];
  if (message.text.trim() === "" && attachments.length === 0) return null;
  return {
    text: message.text,
    attachments,
    ...(message.context === undefined ? {} : { context: message.context }),
  };
}

/** Why the bot's reply to the user's own message failed; null when its last run did not fail. */
export function botReplyFailure(
  runtime: Pick<
    ThreadRuntimeSummary,
    "status" | "lastError" | "lastErrorClass" | "usageLimitResetAt"
  > | null,
): BotRunFailure | null {
  if (runtime?.status !== "failed") return null;
  const message = runtime.lastError ?? "";
  return {
    reason: botFailureReason(runtime.lastErrorClass, message),
    message,
    ...(runtime.usageLimitResetAt == null ? {} : { resetsAt: runtime.usageLimitResetAt }),
    retryable: true,
  };
}

const NO_CHOICES: ReadonlyArray<string> = [];

/**
 * The answers to offer under the bot's latest message. Sending one is a normal message with that
 * text.
 */
export function botReplyChoicesShown(input: {
  readonly bot: Pick<Bot, "replyChoices">;
  readonly latestRun: { readonly runId: RunId; readonly status: string } | null;
  readonly canSend: boolean;
}): ReadonlyArray<string> {
  const offered = input.bot.replyChoices;
  if (!input.canSend || offered === undefined) return NO_CHOICES;
  // Another run since, even one not yet in the bot's record, makes them old.
  if (input.latestRun?.runId !== offered.runId || input.latestRun.status !== "completed") {
    return NO_CHOICES;
  }
  return offered.choices.length <= BOT_REPLY_CHOICES_MAX
    ? offered.choices
    : offered.choices.slice(0, BOT_REPLY_CHOICES_MAX);
}

export type BotStarter =
  | { readonly kind: "job"; readonly example: string }
  | { readonly kind: "abilities" }
  | { readonly kind: "every-morning" };

const JOB_EXAMPLE_MAX_LENGTH = 60;

/** The first thing the bot's job tells it to do, short enough for a button and whole as a message. */
function jobExample(instructions: string): string | null {
  const text = botReplyExcerpt(instructions, instructions.length);
  if (text === null) return null;
  for (const sentence of text.split(/(?<=[.!?])\s+/u).slice(0, 5)) {
    // "You are…" describes the bot; sent as a message it asks for nothing.
    if (/^(?:you|your|i|my)\b/iu.test(sentence)) continue;
    const whole = sentence.replace(/[.:;,]+$/u, "").trim();
    if (whole.length <= JOB_EXAMPLE_MAX_LENGTH) {
      if (whole !== "") return whole;
      continue;
    }
    // A clause still reads as a request where a cut word would not, but "Each morning" alone asks for nothing.
    const [first = "", second = ""] = whole.split(/[,;:(]\s?|\s(?:and|then)\s/iu);
    const clause = (
      /^(?:each|every|when|whenever|if|once|after|before)\b/iu.test(first) ? second : first
    ).trim();
    if (clause.length <= JOB_EXAMPLE_MAX_LENGTH && clause.split(/\s+/u).length > 2) {
      return clause.charAt(0).toUpperCase() + clause.slice(1);
    }
  }
  return null;
}

/** What to offer in an empty chat; a tap sends it. No job of its own leaves the first out. */
export function botStarters(bot: Pick<Bot, "instructions">): ReadonlyArray<BotStarter> {
  const example = jobExample(bot.instructions);
  return [
    ...(example === null ? [] : [{ kind: "job", example } as const]),
    { kind: "abilities" },
    { kind: "every-morning" },
  ];
}
