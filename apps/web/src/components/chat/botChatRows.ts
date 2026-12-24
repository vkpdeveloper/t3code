import {
  type BotChatSessionStart,
  botChatTimeBreak,
  placeBotChatSessions,
} from "@t3tools/client-runtime/bots";
import type { BotChatActivity } from "@t3tools/shared/botChatActivity";
import {
  type EnvironmentId,
  MessageId,
  type RunId,
  type TurnItemId,
} from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { isCompactionCommandMessage } from "@t3tools/contracts/orchestrationV2";

import type { TimelineEntry } from "../../session-logic";
import type { ChatMessage } from "../../types";
import type { MessagesTimelineRow, TimelineLatestRun } from "./MessagesTimeline.logic";

type MessageRow = Extract<MessagesTimelineRow, { kind: "message" }>;

const BOT_STATUS_ROW_ID = "bot-status";

function messageRow(
  entry: TimelineEntry,
  message: ChatMessage,
  projectedItem?: MessageRow["projectedItem"],
): MessageRow {
  return {
    kind: "message",
    id: entry.id,
    createdAt: entry.createdAt,
    message,
    ...(projectedItem === undefined ? {} : { projectedItem }),
    showAssistantMeta: false,
    showAssistantCopyButton: false,
    assistantCopyStreaming: false,
  };
}

/** Words the bot sent another way than a reply (`send_to_user`, a plan), as a reply of its own. */
function botWords(entry: TimelineEntry, text: string, runId: ChatMessage["runId"]): MessageRow {
  const row = messageRow(entry, {
    id: MessageId.make(entry.id),
    role: "assistant",
    text,
    runId,
    streaming: false,
    createdAt: entry.createdAt,
    updatedAt: entry.createdAt,
  });
  return { ...row, historyEndOrdinal: entry.historyOrdinal };
}

/** The row a bot's chat shows for an entry; null for its work, which the chat leaves out. */
function botChatRow(entry: TimelineEntry): MessagesTimelineRow | null {
  switch (entry.kind) {
    case "message": {
      const { message } = entry;
      if (message.role === "system" || isCompactionCommandMessage(message)) return null;
      // A finished reply with no words (the bot answered with a reaction or a motion) is no bubble.
      if (
        message.role === "assistant" &&
        !message.streaming &&
        message.text.trim() === "" &&
        (message.attachments?.length ?? 0) === 0
      ) {
        return null;
      }
      return messageRow(entry, message, entry.projectedItem);
    }
    case "sent-message":
      return entry.text.trim() === "" ? null : botWords(entry, entry.text, entry.runId);
    case "proposed-plan":
      return botWords(entry, entry.proposedPlan.planMarkdown, entry.proposedPlan.runId);
    case "html-render":
      return {
        kind: "html-render",
        id: entry.id,
        historyEndOrdinal: entry.historyOrdinal,
        createdAt: entry.createdAt,
        htmlRender: entry.htmlRender,
      };
    case "home-widget":
      return {
        kind: "home-widget",
        id: entry.id,
        historyEndOrdinal: entry.historyOrdinal,
        createdAt: entry.createdAt,
        widgetId: entry.widgetId,
      };
    case "mcp-app":
      return {
        kind: "mcp-app",
        id: entry.id,
        historyEndOrdinal: entry.historyOrdinal,
        createdAt: entry.createdAt,
        sourceThreadId: entry.sourceThreadId,
        itemId: entry.itemId,
        revision: entry.revision,
        mcpApp: entry.mcpApp,
      };
    case "work":
    case "event":
      return null;
  }
}

// Entries keep their object while unchanged, so their row is derived once.
const chatRowByEntry = new WeakMap<TimelineEntry, MessagesTimelineRow | null>();

/** The row a bot's chat shows for an entry, the same object for an entry it saw before. */
export function cachedBotChatRow(entry: TimelineEntry): MessagesTimelineRow | null {
  let row = chatRowByEntry.get(entry);
  if (row === undefined) {
    row = botChatRow(entry);
    chatRowByEntry.set(entry, row);
  }
  return row;
}

const authorOf = (row: MessagesTimelineRow) =>
  row.kind === "message" ? row.message.role : row.kind === "bot-time" ? null : "assistant";

/**
 * A bot's thread as a chat: the user's and the bot's messages as bubbles, a time where the talk
 * paused, and one status line while the bot works. Its work, the prompts that woke it and every
 * notice stay out; "Show work" brings back the full timeline.
 */
export function deriveBotChatRows(input: {
  readonly timelineEntries: ReadonlyArray<TimelineEntry>;
  readonly isWorking: boolean;
  readonly activity: BotChatActivity | null;
  /** The thread's latest run, whose failure the status line reports. */
  readonly latestRun?: TimelineLatestRun | null;
  /** Its "needs your OK" cards, oldest first, placed among the messages by when they were asked. */
  readonly okCards?: ReadonlyArray<BotOkCard>;
  /** The sessions it started or watches, each under one reply (see `placeBotChatSessions`). */
  readonly sessions?: ReadonlyArray<BotChatSessionStart>;
  /** The bot's thread's, which a link naming no environment means. */
  readonly environmentId: EnvironmentId;
}): MessagesTimelineRow[] {
  const rows: MessagesTimelineRow[] = [];
  let previousMs: number | null = null;
  const push = (row: MessagesTimelineRow, createdAt: string) => {
    const atMs = Date.parse(createdAt);
    if (Number.isFinite(atMs)) {
      if (botChatTimeBreak(previousMs, atMs)) {
        rows.push({ kind: "bot-time", id: `bot-time:${row.id}`, createdAt });
      }
      previousMs = atMs;
    }
    rows.push(row);
  };
  const cards = input.okCards ?? [];
  let nextCard = 0;
  const pushCardsUntil = (createdAt: string | null) => {
    while (nextCard < cards.length) {
      const card = cards[nextCard]!;
      if (createdAt !== null && card.createdAt > createdAt) return;
      push(
        { kind: "bot-ok", id: `bot-ok:${card.id}`, createdAt: card.createdAt, card },
        card.createdAt,
      );
      nextCard += 1;
    }
  };
  const shown: Array<{ entry: TimelineEntry; row: MessagesTimelineRow }> = [];
  const replies: ChatMessage[] = [];
  for (const entry of input.timelineEntries) {
    const row = cachedBotChatRow(entry);
    if (row === null) continue;
    shown.push({ entry, row });
    if (row.kind === "message" && row.message.role === "assistant") replies.push(row.message);
  }
  const placed = placeBotChatSessions(replies, input.sessions ?? [], input.environmentId);
  const pushSessions = (refs: ReadonlyArray<ScopedThreadRef> = []) => {
    const [first] = refs;
    if (first === undefined) return;
    rows.push({
      kind: "bot-sessions",
      id: `bot-sessions:${first.environmentId}:${first.threadId}`,
      createdAt: null,
      refs,
    });
  };
  let replyIndex = 0;
  for (const { entry, row } of shown) {
    pushCardsUntil(entry.createdAt);
    push(row, entry.createdAt);
    if (row.kind === "message" && row.message.role === "assistant") {
      pushSessions(placed.byReply[replyIndex]);
      replyIndex += 1;
    }
  }
  pushCardsUntil(null);
  pushSessions(placed.trailing);
  // The status line and the bot's reply never show together: the reply takes the line's place in
  // the same render, and a line with nothing under it keeps its place, so the list moves once.
  const lastMessage = shown.findLast(({ row }) => row.kind === "message")?.row;
  const reply =
    lastMessage?.kind === "message" && lastMessage.message.role === "assistant"
      ? lastMessage
      : undefined;
  const status = (
    activity: BotChatActivity | null,
    streamingReply?: { readonly itemId: TurnItemId | undefined; readonly text: string },
    failed?: { readonly runId: RunId; readonly message: ChatMessage },
  ) =>
    rows.push({
      kind: "bot-status",
      id: BOT_STATUS_ROW_ID,
      createdAt: null,
      activity,
      ...(streamingReply === undefined ? {} : { streamingReply }),
      ...(failed === undefined ? {} : { failed }),
    });
  if (reply?.message.streaming) {
    // Its first words hide the line (`BotChatStatus`), in the render that shows them.
    if (input.isWorking) {
      status(input.activity ?? { kind: "thinking" }, {
        itemId: reply.projectedItem?.item.id,
        text: reply.message.text,
      });
    }
  } else if (reply !== undefined) {
    // A finished reply has said its piece; a step after it, such as a command, brings the line back.
    if (input.isWorking && input.activity !== null && input.activity.kind !== "thinking") {
      status(input.activity);
    }
  } else if (lastMessage?.kind === "message") {
    // Until the bot answers, the line keeps its place, empty while it doesn't work, so a run that
    // ends without a reply doesn't drop the list. A run the user's message started that failed
    // says so there, until they send another.
    const latestRun = input.latestRun;
    const failed =
      !input.isWorking &&
      latestRun?.status === "failed" &&
      lastMessage.message.runId === latestRun.runId
        ? { runId: latestRun.runId, message: lastMessage.message }
        : undefined;
    status(input.isWorking ? input.activity : null, undefined, failed);
  }
  // Messages in a row from one side sit close together, their touching corners tightened.
  return rows.map((row, index) => {
    if (row.kind !== "message") return row;
    const author = authorOf(row);
    const previous = rows[index - 1];
    const next = rows[index + 1];
    const groupedWithPrevious = previous?.kind === "message" && authorOf(previous) === author;
    const groupedWithNext = next?.kind === "message" && authorOf(next) === author;
    return groupedWithNext || groupedWithPrevious
      ? { ...row, groupedWithNext, groupedWithPrevious }
      : row;
  });
}
