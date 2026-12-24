import {
  type BotChatExtra,
  botRetryMessage,
  placeBotChatExtras,
} from "@t3tools/client-runtime/bot-chat";
import {
  type BotChatSessionStart,
  botChatTimeBreak,
  placeBotChatSessions,
} from "@t3tools/client-runtime/bots";
import {
  type ThreadFeedEntry,
  type ThreadFeedLatestRun,
  threadFeedRunIsUnsettled,
} from "@t3tools/client-runtime/work-log/thread-feed";
import type { EnvironmentId, RunId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard, BotThreadNote } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { isCompactionCommandMessage } from "@t3tools/contracts/orchestrationV2";
import { voiceMessageDuration } from "@t3tools/shared/speech";
import { msg } from "gt-i18n";

import type { MessageResolver } from "../../i18n/messages.ts";
import type { OutgoingMessage } from "../../state/threadOutbox.ts";

/** A row the bot's chat adds between its messages. */
export type BotChatExtraRow = { readonly id: string; readonly createdAt: string } & (
  | { readonly type: "bot-time" }
  /** "Seen" under the user's last message while the bot works on it, before it answers. */
  | { readonly type: "bot-seen" }
  /** One line while the bot works, which reads what it is doing live. */
  | { readonly type: "bot-status"; readonly runId: RunId; readonly startedAt: string | null }
  /** The run the user's last message started failed, until they send another. */
  | {
      readonly type: "bot-failed";
      readonly runId: RunId;
      readonly retry: ReturnType<typeof botRetryMessage>;
    }
  /** What happened beside the messages: a run of its own that failed, a session that ended. */
  | { readonly type: "bot-extra"; readonly extra: BotChatExtra }
  /** Answers to the bot's last message, to send in one tap. */
  | { readonly type: "bot-choices"; readonly choices: ReadonlyArray<string> }
  /** The sessions it started or watches, under the reply that says so. */
  | { readonly type: "bot-sessions"; readonly refs: ReadonlyArray<ScopedThreadRef> }
  /** An action it asks the user to approve, and how they answered. */
  | { readonly type: "bot-ok"; readonly card: BotOkCard }
  /** In any thread: the user tagging one of their bots, or its answer. */
  | { readonly type: "bot-note"; readonly note: BotThreadNote }
);
export type BotChatRow = ThreadFeedEntry | BotChatExtraRow;

type MessageEntry = Extract<ThreadFeedEntry, { readonly type: "message" }>;

function showsInChat(entry: ThreadFeedEntry): boolean {
  switch (entry.type) {
    case "message": {
      const { message } = entry;
      if (message.role === "user") return !isCompactionCommandMessage(message);
      // A finished reply with no words (the bot answered with a reaction or a motion) is no bubble.
      return (
        message.streaming || message.text.trim() !== "" || (message.attachments ?? []).length > 0
      );
    }
    case "sent-message":
      return entry.text.trim() !== "";
    case "html-render":
    case "mcp-app":
      return true;
    default:
      return false;
  }
}

/** Drawn over the bubble from the phone's copy; other files are named in its text. */
export const isOutgoingPicture = (file: OutgoingMessage["attachments"][number]) =>
  file.kind === "image";

/** A message on its way, under the id its thread will list it by, so its bubble stays in place. */
export function outgoingFeedEntry(message: OutgoingMessage, m: MessageResolver): MessageEntry {
  const { messageId: id, createdAt } = message;
  const files = message.attachments
    .filter((file) => !isOutgoingPicture(file))
    .map((file) => (voiceMessageDuration(file) === null ? file.name : m(msg("Voice message"))));
  return {
    type: "message",
    id,
    createdAt,
    message: {
      id,
      role: "user",
      text: [message.text, ...files].filter((line) => line.trim() !== "").join("\n"),
      attachments: [],
      ...(message.context === undefined ? {} : { context: message.context }),
      runId: null,
      streaming: false,
      visibility: "local",
      sourceThreadId: message.threadId,
      createdAt,
      updatedAt: createdAt,
    },
  };
}

/** The messages a bot's chat shows, as `botChatExtras` places what happened beside them. */
export const botChatMessages = (feed: ReadonlyArray<ThreadFeedEntry>) =>
  feed
    .filter(showsInChat)
    .flatMap((entry) =>
      entry.type === "message"
        ? [{ createdAt: entry.createdAt, role: entry.message.role, runId: entry.message.runId }]
        : entry.type === "sent-message"
          ? [{ createdAt: entry.createdAt, role: "assistant", runId: entry.runId }]
          : [],
    );

/** The bot's bubbles: its messages, and words it sent with `send_to_user`. */
export function isBotReply(row: BotChatRow | undefined): boolean {
  return (
    row?.type === "sent-message" || (row?.type === "message" && row.message.role === "assistant")
  );
}

/**
 * The bot has seen the chat's last message when it is the user's and the run it started or
 * steered is under way. A reply, or the run ending, takes "Seen" away.
 */
function seenMessageId(
  last: ThreadFeedEntry | undefined,
  latestRun: ThreadFeedLatestRun | null,
): string | null {
  return last?.type === "message" &&
    last.message.role === "user" &&
    last.message.runId !== null &&
    last.message.runId === latestRun?.runId &&
    (latestRun.status === "running" || latestRun.status === "waiting") &&
    threadFeedRunIsUnsettled(latestRun)
    ? last.id
    : null;
}

/**
 * A bot's thread as a chat, as apps/mobile derives it: its messages, a time where the talk paused,
 * and one status line while the bot works. Its work, the prompts that woke it and every notice
 * stay out.
 */
export function deriveBotChatRows(input: {
  readonly feed: ReadonlyArray<ThreadFeedEntry>;
  readonly latestRun: ThreadFeedLatestRun | null;
  /** Its "needs your OK" cards, oldest first, placed among the messages by when they were asked. */
  readonly okCards: ReadonlyArray<BotOkCard>;
  /** The sessions it started or watches, each under one reply (see `placeBotChatSessions`). */
  readonly sessions: ReadonlyArray<BotChatSessionStart>;
  /** What happened beside the messages it shows (see `botChatMessages`). */
  readonly extras: ReadonlyArray<BotChatExtra>;
  readonly choices: ReadonlyArray<string>;
  /** The bot's thread's, which a link naming no environment means. */
  readonly environmentId: EnvironmentId;
}): ReadonlyArray<BotChatRow> {
  const { latestRun, okCards } = input;
  const rows: BotChatRow[] = [];
  let previousMs: number | null = null;
  const push = (row: BotChatRow) => {
    const atMs = Date.parse(row.createdAt);
    if (Number.isFinite(atMs)) {
      if (botChatTimeBreak(previousMs, atMs)) {
        rows.push({ type: "bot-time", id: `bot-time:${row.id}`, createdAt: row.createdAt });
      }
      previousMs = atMs;
    }
    rows.push(row);
  };
  let nextCard = 0;
  const pushCardsUntil = (createdAt: string | null) => {
    for (let card = okCards[nextCard]; card !== undefined; card = okCards[nextCard]) {
      if (createdAt !== null && card.createdAt > createdAt) return;
      push({ type: "bot-ok", id: `bot-ok:${card.id}`, createdAt: card.createdAt, card });
      nextCard += 1;
    }
  };
  const shown = input.feed.filter(showsInChat);
  const replyOf = (entry: ThreadFeedEntry) =>
    entry.type === "sent-message"
      ? entry
      : entry.type === "message" && entry.message.role === "assistant"
        ? entry.message
        : null;
  const replies = shown.map(replyOf).filter((reply) => reply !== null);
  const placed = placeBotChatSessions(replies, input.sessions, input.environmentId);
  const pushSessions = (refs: ReadonlyArray<ScopedThreadRef> = []) => {
    const [first] = refs;
    if (first === undefined) return;
    rows.push({
      type: "bot-sessions",
      id: `bot-sessions:${first.environmentId}:${first.threadId}`,
      createdAt: rows.at(-1)?.createdAt ?? "",
      refs,
    });
  };
  const seenId = seenMessageId(shown.at(-1), latestRun);
  let replyIndex = 0;
  const placedExtras = placeBotChatExtras(
    shown,
    input.extras,
    (extra) => ({ type: "bot-extra", id: extra.id, createdAt: extra.createdAt, extra }) as const,
  );
  for (const entry of placedExtras) {
    if (entry.type === "bot-extra" && entry.extra.kind === "new") {
      // Goes above the time of what it marks, not between the two.
      pushCardsUntil(entry.createdAt);
      rows.push(entry);
      continue;
    }
    pushCardsUntil(entry.createdAt);
    push(entry);
    if (entry.type === "bot-extra") continue;
    if (entry.id === seenId) {
      rows.push({ type: "bot-seen", id: `bot-seen:${entry.id}`, createdAt: entry.createdAt });
    }
    if (replyOf(entry) !== null) {
      pushSessions(placed.byReply[replyIndex]);
      replyIndex += 1;
    }
  }
  pushCardsUntil(null);
  pushSessions(placed.trailing);
  if (input.choices.length > 0 && latestRun !== null) {
    rows.push({
      type: "bot-choices",
      id: `bot-choices:${latestRun.runId}`,
      createdAt: latestRun.completedAt ?? rows.at(-1)?.createdAt ?? "",
      choices: input.choices,
    });
  }
  if (threadFeedRunIsUnsettled(latestRun)) {
    rows.push({
      type: "bot-status",
      id: "bot-status",
      createdAt: latestRun.startedAt ?? rows.at(-1)?.createdAt ?? "",
      runId: latestRun.runId,
      startedAt: latestRun.startedAt,
    });
  }
  // The run the user's last message started failed: the chat says so until they send another.
  const lastUser = shown.findLast(
    (entry): entry is MessageEntry => entry.type === "message" && entry.message.role === "user",
  );
  if (latestRun?.status === "failed" && lastUser?.message.runId === latestRun.runId) {
    rows.push({
      type: "bot-failed",
      id: `bot-failed:${latestRun.runId}`,
      createdAt: latestRun.completedAt ?? lastUser.createdAt,
      runId: latestRun.runId,
      retry: botRetryMessage(lastUser.message),
    });
  }
  return rows;
}

/** Places bot notes among a thread's rows by when they were posted. */
export function withBotNotes<Row extends { readonly createdAt: string }>(
  rows: ReadonlyArray<Row>,
  notes: ReadonlyArray<BotThreadNote>,
): ReadonlyArray<Row | BotChatExtraRow> {
  if (notes.length === 0) return rows;
  const placed: Array<Row | BotChatExtraRow> = [];
  let next = 0;
  const pushUntil = (createdAt: string | null) => {
    for (let note = notes[next]; note !== undefined; note = notes[next]) {
      if (createdAt !== null && note.createdAt > createdAt) return;
      placed.push({ type: "bot-note", id: `bot-note:${note.id}`, createdAt: note.createdAt, note });
      next += 1;
    }
  };
  for (const row of rows) {
    pushUntil(row.createdAt === "" ? null : row.createdAt);
    placed.push(row);
  }
  pushUntil(null);
  return placed;
}

/** The bot's replies newer than `leftEndAt`, the newest row when the reader scrolled up. */
export function newBotReplyCount(rows: ReadonlyArray<BotChatRow>, leftEndAt: string): number {
  return rows.filter((row) => row.createdAt > leftEndAt && isBotReply(row)).length;
}
