import { type BotChatActivity, botChatTimeBreak } from "@t3tools/client-runtime/bots";
import { type BotOkCard, isCompactionCommandMessage, MessageId } from "@t3tools/contracts";

import type { TimelineEntry } from "../../session-logic";
import type { ChatMessage } from "../../types";
import type { MessagesTimelineRow } from "./MessagesTimeline.logic";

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
  /** Its "needs your OK" cards, oldest first, placed among the messages by when they were asked. */
  readonly okCards?: ReadonlyArray<BotOkCard>;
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
  for (const entry of input.timelineEntries) {
    const row = botChatRow(entry);
    if (row === null) continue;
    pushCardsUntil(entry.createdAt);
    push(row, entry.createdAt);
  }
  pushCardsUntil(null);
  if (input.isWorking && input.activity !== null) {
    rows.push({
      kind: "bot-status",
      id: BOT_STATUS_ROW_ID,
      createdAt: null,
      activity: input.activity,
    });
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
