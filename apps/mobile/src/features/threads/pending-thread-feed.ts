import type { BotChatExtra, botRetryMessage } from "@t3tools/client-runtime/bot-chat";
import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard, BotThreadNote } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { ThreadGuestMessage, ThreadGuestShare } from "@t3tools/contracts/guestShare";
import { isCompactionCommandMessage } from "@t3tools/contracts/orchestrationV2";
import {
  LIVE_ACTIVITY_ROW_ID,
  terminalAnswerIds,
  type ThreadFeedEntry,
  type ThreadFeedLatestRun,
  threadFeedRunIsUnsettled,
} from "@t3tools/client-runtime/work-log/thread-feed";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { threadHasCaughtUpTo } from "@t3tools/client-runtime/state/threads";
import { resolveUserMessageGrouping } from "@t3tools/client-runtime/user-message";
import { mSource, msg } from "gt-react-native";
import type { MessageResolver } from "../../i18n/messages";
import type {
  AcknowledgedThreadMessage,
  QueuedThreadMessage,
} from "../../state/thread-outbox-model";

/**
 * A guest's message waiting for the owner's Send or Dismiss. It is a feed row, not the list
 * footer, so the feed follows it arriving and leaving the way it follows any row.
 */
export interface GuestPendingFeedEntry {
  readonly type: "guest-pending";
  readonly id: string;
  readonly createdAt: string;
  readonly guestName: string;
  readonly message: ThreadGuestMessage;
}

export type PendingThreadFeedEntry = ThreadFeedEntry & {
  readonly pendingMessage?: QueuedThreadMessage;
  readonly acknowledged?: boolean;
};

// An acknowledged row stops being pending once the thread catches up to it,
// even when the feed hides that message (a rolled-back or cancelled run).
export function selectPendingAcknowledgedMessages(
  acknowledged: ReadonlyArray<AcknowledgedThreadMessage>,
  thread: {
    readonly threadKey: string | null;
    readonly queuedMessages: ReadonlyArray<QueuedThreadMessage>;
    readonly sequence: number;
    readonly projectedMessages: ReadonlyArray<{ readonly id: string }> | undefined;
  },
): ReadonlyArray<AcknowledgedThreadMessage> {
  return acknowledged.filter(
    (message) =>
      scopedThreadKey(message.environmentId, message.threadId) === thread.threadKey &&
      !thread.queuedMessages.some((queued) => queued.messageId === message.messageId) &&
      !threadHasCaughtUpTo(message, {
        sequence: thread.sequence,
        messages: thread.projectedMessages,
      }),
  );
}

/**
 * Holds the turn's fold slot while a sent message waits for its run, so the live "Working for"
 * row replaces it in place instead of being inserted.
 */
export interface PendingFoldFeedEntry {
  readonly type: "pending-fold";
  readonly id: string;
  readonly createdAt: string;
  readonly messageId: string;
}

/** A bot's chat: the time above a message sent long after the one before it. */
export interface BotChatTimeFeedEntry {
  readonly type: "bot-time";
  readonly id: string;
  readonly createdAt: string;
}

/** A bot's chat: "Seen" under the user's last message while the bot works on it, before it answers. */
export interface BotChatSeenFeedEntry {
  readonly type: "bot-seen";
  readonly id: string;
  readonly createdAt: string;
}

/**
 * The bot has seen the chat's last message when it is the user's and the run it started or
 * steered is under way. A reply, or the run ending, takes "Seen" away.
 */
export function botChatSeenMessageId(
  last: ThreadFeedRow | undefined,
  latestRun: ThreadFeedLatestRun | null,
): string | null {
  return last?.type === "message" &&
    last.message.role === "user" &&
    last.pendingMessage === undefined &&
    last.message.runId !== null &&
    last.message.runId === latestRun?.runId &&
    (latestRun.status === "running" || latestRun.status === "waiting") &&
    threadFeedRunIsUnsettled(latestRun)
    ? last.id
    : null;
}

/** A bot's chat: one line while the bot works, which reads what it is doing live. */
export interface BotChatStatusFeedEntry {
  readonly type: "bot-status";
  readonly id: string;
  readonly createdAt: string;
  readonly runId: RunId;
}

/** A bot's chat: the run the user's last message started failed, until they send another. */
export interface BotChatFailedFeedEntry {
  readonly type: "bot-failed";
  readonly id: string;
  readonly createdAt: string;
  readonly runId: RunId;
  /** That message to send again as it was; null when it was not the user's own words. */
  readonly retry: BotRetryMessage | null;
}

export type BotRetryMessage = NonNullable<ReturnType<typeof botRetryMessage>>;

/** A bot's chat: something that happened beside its messages, such as a run of its own that failed. */
export interface BotChatExtraFeedEntry {
  readonly type: "bot-extra";
  readonly id: string;
  readonly createdAt: string;
  readonly extra: BotChatExtra;
}

/** A bot's chat: answers to pick under its latest message. */
export interface BotChatChoicesFeedEntry {
  readonly type: "bot-choices";
  readonly id: string;
  readonly createdAt: string;
  readonly choices: ReadonlyArray<string>;
}

/** A bot's chat: the sessions it started or watches, under the reply that says so. */
export interface BotSessionsFeedEntry {
  readonly type: "bot-sessions";
  readonly id: string;
  readonly createdAt: string;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
}

/** A bot's chat: an action it asks the user to approve, and how they answered. */
export interface BotOkFeedEntry {
  readonly type: "bot-ok";
  readonly id: string;
  readonly createdAt: string;
  readonly card: BotOkCard;
}

/** The user tagging one of their bots, or its answer; the thread's agent never reads it. */
export interface BotNoteFeedEntry {
  readonly type: "bot-note";
  readonly id: string;
  readonly createdAt: string;
  readonly note: BotThreadNote;
}

/** A row of the thread feed's list. */
export type ThreadFeedRow =
  | PendingThreadFeedEntry
  | GuestPendingFeedEntry
  | PendingFoldFeedEntry
  | BotChatTimeFeedEntry
  | BotChatSeenFeedEntry
  | BotChatStatusFeedEntry
  | BotChatFailedFeedEntry
  | BotChatExtraFeedEntry
  | BotChatChoicesFeedEntry
  | BotOkFeedEntry
  | BotSessionsFeedEntry
  | BotNoteFeedEntry;

/** A row only a bot draws, which no history position or pending message stands behind. */
export function isBotFeedRow<Row extends { readonly type: string }>(
  row: Row,
): row is Extract<Row, { readonly type: `bot-${string}` }> {
  return row.type.startsWith("bot-");
}

export type GroupedThreadFeedRow = ThreadFeedRow & {
  readonly terminalAssistant: boolean;
  readonly failedRun: boolean;
  readonly userMessageGrouping: ReturnType<typeof resolveUserMessageGrouping>;
};

export function createThreadFeedGrouping() {
  const rows = new WeakMap<ThreadFeedRow, GroupedThreadFeedRow>();
  const ungrouped = resolveUserMessageGrouping(undefined, undefined, undefined);
  return (
    feed: ReadonlyArray<ThreadFeedRow>,
    options: {
      readonly workflowOpeningMessageId?: string;
      readonly setupAnchorIndex?: number;
      readonly unfoldedFeed?: ReadonlyArray<ThreadFeedEntry>;
      readonly failedRunIds?: ReadonlySet<RunId>;
    },
  ): ReadonlyArray<GroupedThreadFeedRow> => {
    // Folding can hide the last answer. Only that answer owns the response's footer.
    const terminalAnswers = terminalAnswerIds(
      options.unfoldedFeed ?? feed.filter((entry) => entry.type === "message"),
    );
    const groupingMessage = (index: number) => {
      const entry = feed[index];
      return entry?.type === "message" &&
        entry.message.role === "user" &&
        !isCompactionCommandFeedEntry(entry) &&
        entry.message.id !== options.workflowOpeningMessageId
        ? entry.message
        : undefined;
    };
    return feed.map((entry, index) => {
      const message = groupingMessage(index);
      const grouping =
        message === undefined
          ? ungrouped
          : resolveUserMessageGrouping(
              message,
              index - 1 === options.setupAnchorIndex ? undefined : groupingMessage(index - 1),
              index === options.setupAnchorIndex ? undefined : groupingMessage(index + 1),
            );
      const assistant =
        entry.type === "message" && entry.message.role === "assistant" ? entry.message : null;
      const terminalAssistant = assistant !== null && terminalAnswers.has(assistant.id);
      const failedRun =
        terminalAssistant &&
        assistant.runId !== null &&
        options.failedRunIds?.has(assistant.runId) === true;
      const previous = rows.get(entry);
      if (
        previous?.terminalAssistant === terminalAssistant &&
        previous.failedRun === failedRun &&
        previous.userMessageGrouping.groupedWithPrevious === grouping.groupedWithPrevious &&
        previous.userMessageGrouping.groupedWithNext === grouping.groupedWithNext &&
        previous.userMessageGrouping.continuesSteer === grouping.continuesSteer
      )
        return previous;
      const row = { ...entry, userMessageGrouping: grouping, terminalAssistant, failedRun };
      rows.set(entry, row);
      return row;
    });
  };
}

/** Waiting guest messages go after the transcript, oldest first. */
export function appendGuestPendingMessages(
  presentedFeed: ReadonlyArray<PendingThreadFeedEntry | PendingFoldFeedEntry>,
  share: ThreadGuestShare | null,
  resolve: MessageResolver = mSource,
): ReadonlyArray<ThreadFeedRow> {
  const pending = share?.messages.filter((message) => message.status === "pending") ?? [];
  if (share === null || pending.length === 0) return presentedFeed;
  const guestName = share.guestName ?? resolve(msg("Guest"));
  return [
    ...presentedFeed,
    ...pending.map((message): GuestPendingFeedEntry => ({
      type: "guest-pending",
      id: `guest-pending:${message.id}`,
      createdAt: message.submittedAt,
      guestName,
      message,
    })),
  ];
}

export function appendPendingThreadMessages(
  presentedFeed: ReadonlyArray<ThreadFeedEntry>,
  feed: ReadonlyArray<ThreadFeedEntry>,
  queuedMessages: ReadonlyArray<QueuedThreadMessage>,
): ReadonlyArray<PendingThreadFeedEntry> {
  if (queuedMessages.length === 0) return presentedFeed;
  const deliveredIds = new Set(
    feed.flatMap((entry) => (entry.type === "message" ? [entry.message.id] : [])),
  );
  return [
    ...presentedFeed.map((entry): PendingThreadFeedEntry => {
      const pendingMessage = queuedMessages.find(
        (message) => message.creation !== undefined && message.messageId === entry.id,
      );
      return pendingMessage ? { ...entry, pendingMessage, acknowledged: false } : entry;
    }),
    ...queuedMessages
      .filter((message) => !deliveredIds.has(message.messageId))
      .map((pendingMessage): PendingThreadFeedEntry => ({
        type: "message",
        id: pendingMessage.messageId,
        createdAt: pendingMessage.createdAt,
        pendingMessage,
        message: {
          id: pendingMessage.messageId,
          role: "user",
          text: pendingMessage.text,
          attachments: [],
          context: pendingMessage.context,
          createdAt: pendingMessage.createdAt,
          updatedAt: pendingMessage.createdAt,
          runId: null,
          streaming: false,
          visibility: "local",
          sourceThreadId: pendingMessage.threadId,
        },
      })),
  ];
}

/**
 * Messages the server accepted but has not projected yet. A new thread's first message stays
 * anchored until the server's copy loads, and keeps its local attachments so its media does
 * not drop out of the feed in between.
 */
export function appendAcceptedThreadMessages(
  feed: ReadonlyArray<ThreadFeedEntry>,
  acknowledged: ReadonlyArray<QueuedThreadMessage>,
  creation: QueuedThreadMessage | null,
): ReadonlyArray<PendingThreadFeedEntry> {
  const accepted =
    creation === null || acknowledged.some((message) => message.messageId === creation.messageId)
      ? acknowledged
      : [...acknowledged, creation];
  if (accepted.length === 0) return feed;
  return appendPendingThreadMessages(feed, feed, accepted).map((entry) =>
    entry.pendingMessage ? { ...entry, acknowledged: true } : entry,
  );
}

/**
 * Ends the feed with the rows a starting run will fill, while its last row is a sent message no
 * run has picked up: the fold slot and the live activity row, under the activity row's own key.
 * The run's rows then replace them in place instead of being inserted.
 */
export function createPendingTurnAppender() {
  let fold: PendingFoldFeedEntry | null = null;
  let activity: Extract<ThreadFeedEntry, { readonly type: "thinking" }> | null = null;
  return (
    feed: ReadonlyArray<PendingThreadFeedEntry>,
    options: { readonly zen: boolean },
    resolve: MessageResolver = mSource,
  ): ReadonlyArray<PendingThreadFeedEntry | PendingFoldFeedEntry> => {
    const last = feed.at(-1);
    if (
      last?.type !== "message" ||
      last.message.role !== "user" ||
      last.pendingMessage === undefined ||
      last.pendingMessage.creation !== undefined ||
      last.pendingMessage.failure !== undefined ||
      isCompactionCommandMessage(last.message) ||
      feed.some(
        (entry) =>
          (entry.type === "run-fold" && entry.workingSince !== undefined) ||
          (entry.type === "message" && entry.liveFooter !== undefined) ||
          entry.type === "thinking",
      )
    ) {
      return feed;
    }
    const label = last.acknowledged ? resolve(msg("Starting…")) : resolve(msg("Sending…"));
    if (activity?.createdAt !== last.createdAt || activity.label !== label) {
      activity = {
        type: "thinking",
        id: LIVE_ACTIVITY_ROW_ID,
        createdAt: last.createdAt,
        runId: null,
        label,
      };
    }
    if (options.zen) return [...feed, activity];
    if (fold?.messageId !== last.id) {
      fold = {
        type: "pending-fold",
        id: `pending-fold:${last.id}`,
        createdAt: last.createdAt,
        messageId: last.id,
      };
    }
    return [...feed, fold, activity];
  };
}

export function isCompactionCommandFeedEntry(entry: PendingThreadFeedEntry): boolean {
  return (
    entry.type === "message" &&
    entry.pendingMessage === undefined &&
    isCompactionCommandMessage(entry.message)
  );
}

/** Places bot notes among the feed's rows by when they were posted. */
export function withBotNoteFeedRows(
  feed: ReadonlyArray<ThreadFeedRow>,
  notes: ReadonlyArray<BotThreadNote>,
): ReadonlyArray<ThreadFeedRow> {
  if (notes.length === 0) return feed;
  const rows: ThreadFeedRow[] = [];
  let next = 0;
  const pushNotesUntil = (createdAt: string | null) => {
    while (next < notes.length) {
      const note = notes[next]!;
      if (createdAt !== null && note.createdAt > createdAt) return;
      rows.push({ type: "bot-note", id: `bot-note:${note.id}`, createdAt: note.createdAt, note });
      next += 1;
    }
  };
  for (const entry of feed) {
    pushNotesUntil(entry.createdAt === "" ? null : entry.createdAt);
    rows.push(entry);
  }
  pushNotesUntil(null);
  return rows;
}
