import {
  type BotChatSessionStart,
  botChatTimeBreak,
  placeBotChatSessions,
} from "@t3tools/client-runtime/bots";
import { resolveUserMessagePresentation } from "@t3tools/client-runtime/user-message";
import {
  type ThreadFeedEntry,
  type ThreadFeedLatestRun,
  threadFeedRunIsUnsettled,
} from "@t3tools/client-runtime/work-log/thread-feed";
import type { EnvironmentId, RunId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard, BotThreadNote } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { isCompactionCommandMessage } from "@t3tools/contracts/orchestrationV2";
import {
  leadingReply,
  replaceComposerContextReferences,
} from "@t3tools/shared/composerContextReferences";

/** A row the bot's chat adds between its messages. */
export type BotChatExtraRow = { readonly id: string; readonly createdAt: string } & (
  | { readonly type: "bot-time" }
  /** "Seen" under the user's last message while the bot works on it, before it answers. */
  | { readonly type: "bot-seen" }
  /** One line while the bot works, which reads what it is doing live. */
  | { readonly type: "bot-status"; readonly runId: RunId }
  /** The run the user's last message started failed, until they send another. */
  | { readonly type: "bot-failed"; readonly retryText: string | null }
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
 * The user's own message as text to send again. Its context does not go with it, so a reply
 * leaves its quote behind and any other reference reads as its label.
 */
function retryText(message: MessageEntry["message"]): string | null {
  const { text, attribution } = resolveUserMessagePresentation(message);
  if (attribution !== null) return null;
  const body = leadingReply(text, message.context)?.text ?? text;
  const plain = replaceComposerContextReferences(body, (ref) => ref.label).trim();
  return plain === "" ? null : plain;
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
  for (const entry of shown) {
    pushCardsUntil(entry.createdAt);
    push(entry);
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
  if (threadFeedRunIsUnsettled(latestRun)) {
    rows.push({
      type: "bot-status",
      id: "bot-status",
      createdAt: latestRun.startedAt ?? rows.at(-1)?.createdAt ?? "",
      runId: latestRun.runId,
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
      retryText: retryText(lastUser.message),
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
