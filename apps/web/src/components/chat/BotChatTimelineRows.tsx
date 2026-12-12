import type { BotChatActivity } from "@t3tools/shared/botChatActivity";
import {
  type BotId,
  type BotOkCard,
  type EnvironmentId,
  type ScopedThreadRef,
  ThreadId,
} from "@t3tools/contracts";
import { shouldPreserveAssistantLineBreaks } from "@t3tools/shared/assistantInsights";
import { useGT, useMessages } from "gt-react";
import { createContext, memo, use, useRef } from "react";

import { type BotSessionStart, useBotReaction } from "../../state/bots";
import { useAssistantMessageText, useQuietThreadShell } from "../../state/entities";
import { formatChatSeparatorTimestamp } from "../../timestampFormat";
import { cn } from "~/lib/utils";
import ChatMarkdown from "../ChatMarkdown";
import {
  BotMessageReactButton,
  BotMessageTapback,
  BotReplyTapback,
} from "../bots/BotMessageReactions";
import { BotOkCardView } from "../bots/BotOkCard";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { BotChatWords, BotSessionPills } from "../bots/BotSessionPill";
import { replyBubbleEntrance, sentBubbleRef } from "../bots/botChatMotion";
import { useBotPet } from "../bots/petRegistry";
import { AssistantCitationSource } from "./AssistantCitationSource";
import { MessageCopyButton } from "./MessageCopyButton";
import { TimelineRowCtx, type TimelineRow } from "./timelineRowContext";
import { MESSAGE_HEADING_LEVEL, MessageAuthorHeading } from "./TimelineRowParts";
import { UserMessageContent } from "./TimelineUserMessageRow";

/** What a bot's chat needs beside its rows. */
export interface BotChatTimelineOptions {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly botName: string;
  readonly petId: string;
  /** What the bot is doing now; null while idle or while its reply streams into a bubble. */
  readonly activity: BotChatActivity | null;
  /** Its "needs your OK" cards, oldest first. */
  readonly okCards: ReadonlyArray<BotOkCard>;
  /** Where the sessions it started or watches sit among its messages. */
  readonly sessions: ReadonlyArray<BotSessionStart>;
  /** Opens the full timeline, for the work the chat leaves out. */
  readonly onShowWork: () => void;
}

type BotChatContext = Omit<BotChatTimelineOptions, "activity" | "okCards" | "sessions">;

export const BotChatCtx = createContext<BotChatContext | null>(null);

type BotChatRowKind = "message" | "bot-time" | "bot-status" | "bot-ok" | "bot-sessions";

/** The rows a bot's chat draws itself; the rest (published pages, apps) draw as in any thread. */
export function isBotChatRow(
  row: TimelineRow,
): row is Extract<TimelineRow, { kind: BotChatRowKind }> {
  return (
    row.kind === "message" ||
    row.kind === "bot-time" ||
    row.kind === "bot-status" ||
    row.kind === "bot-ok" ||
    row.kind === "bot-sessions"
  );
}

function BotUserMessage({ row }: { row: Extract<TimelineRow, { kind: "message" }> }) {
  const ctx = use(TimelineRowCtx);
  return (
    <div ref={sentBubbleRef(row.message.id, row.message.createdAt)}>
      <UserMessageContent
        row={row}
        bubbleOverlay={
          ctx.threadRef === null ? null : (
            <BotMessageTapback threadRef={ctx.threadRef} messageId={row.message.id} />
          )
        }
      />
    </div>
  );
}

export const BotChatRowContent = memo(function BotChatRowContent({
  row,
}: {
  row: Extract<TimelineRow, { kind: BotChatRowKind }>;
}) {
  return (
    <div
      data-timeline-row-id={row.id}
      data-timeline-row-kind={row.kind}
      data-message-id={row.kind === "message" ? row.message.id : undefined}
      data-message-role={row.kind === "message" ? row.message.role : undefined}
    >
      {row.kind === "bot-time" ? <BotChatTime createdAt={row.createdAt} /> : null}
      {row.kind === "bot-status" ? <BotChatStatus activity={row.activity} /> : null}
      {row.kind === "bot-ok" ? <BotOkCardRow card={row.card} /> : null}
      {row.kind === "bot-sessions" ? <BotSessionsRow refs={row.refs} /> : null}
      {row.kind === "message" && row.message.role === "user" ? (
        <div className={row.groupedWithNext ? "pb-1" : "pb-3"}>
          <BotUserMessage row={row} />
        </div>
      ) : null}
      {row.kind === "message" && row.message.role === "assistant" ? (
        <BotReplyBubble row={row} />
      ) : null}
    </div>
  );
});

/** The sessions the reply above started or watches, each a pill that opens it. */
function BotSessionsRow({ refs }: { readonly refs: ReadonlyArray<ScopedThreadRef> }) {
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  if (ctx.threadRef === null) return null;
  return (
    <BotSessionPills
      environmentId={bot.environmentId}
      botId={bot.botId}
      botThreadRef={ctx.threadRef}
      refs={refs}
    />
  );
}

/** A card the bot asks the user to approve, on the bot's side like its replies. */
function BotOkCardRow({ card }: { readonly card: BotOkCard }) {
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  const gt = useGT();
  const open = gt({ context: "verb, opens a link" })`Open`;
  const text = [
    card.detail ?? "",
    card.link === undefined ? "" : `[${open}](<${card.link.replaceAll(">", "%3E")}>)`,
  ]
    .filter((part) => part !== "")
    .join("\n\n");
  return (
    <div className="pb-5">
      <MessageAuthorHeading>{bot.botName}</MessageAuthorHeading>
      <BotOkCardView
        environmentId={bot.environmentId}
        card={card}
        timestampFormat={ctx.timestampFormat}
        body={
          text === "" ? null : (
            <ChatMarkdown
              text={text}
              cwd={ctx.markdownCwd}
              threadRef={ctx.threadRef ?? undefined}
              isStreaming={false}
              streamingId={card.id}
              headingLevelOffset={MESSAGE_HEADING_LEVEL}
              onRunShellCommand={ctx.onRunShellCommand}
              onImageExpand={ctx.onImageExpand}
            />
          )
        }
      />
    </div>
  );
}

function BotChatTime({ createdAt }: { readonly createdAt: string }) {
  const ctx = use(TimelineRowCtx);
  const m = useMessages();
  return (
    <p className="pt-2 pb-3 text-center text-muted-foreground text-xs tabular-nums">
      {formatChatSeparatorTimestamp(createdAt, ctx.timestampFormat, undefined, m)}
    </p>
  );
}

export function useBotChatActivityLabel(
  environmentId: EnvironmentId,
  activity: BotChatActivity,
): string {
  const gt = useGT();
  // A session it waits on goes by its title, which the client knows.
  const waitedOn = useQuietThreadShell(
    activity.kind === "waiting" && activity.name === null && activity.threadId !== null
      ? { environmentId, threadId: ThreadId.make(activity.threadId) }
      : null,
  );
  switch (activity.kind) {
    case "exploring":
      return gt({ context: "what a bot is doing" })`Exploring`;
    case "building":
      return gt({ context: "what a bot is doing" })`Building`;
    case "running":
      return gt({ context: "what a bot is doing" })`Running`;
    case "browsing":
      return gt({ context: "what a bot is doing" })`Browsing`;
    case "thinking":
      return gt({ context: "what a bot is doing" })`Thinking`;
    case "waiting": {
      const name = activity.name ?? waitedOn?.title.trim();
      return name
        ? gt({ context: "what a bot is doing" })`Waiting on ${{ name }}`
        : gt({ context: "what a bot is doing" })`Waiting`;
    }
  }
}

/** One line while the bot works: its pet in motion and a word for what it does. */
function BotChatStatus({ activity }: { readonly activity: BotChatActivity }) {
  const bot = use(BotChatCtx)!;
  const gt = useGT();
  const pet = useBotPet(bot.environmentId, bot.petId);
  const label = useBotChatActivityLabel(bot.environmentId, activity);
  const reaction = useBotReaction(bot.environmentId, bot.botId);
  const state =
    reaction ??
    (activity.kind === "exploring" || activity.kind === "browsing"
      ? "searching"
      : activity.kind === "thinking" || activity.kind === "waiting"
        ? "thinking"
        : "working");
  return (
    <div className="pb-3">
      <button
        type="button"
        onClick={bot.onShowWork}
        aria-label={gt`${{ label }}. Show work`}
        className="t3-bot-pill-in flex h-8 items-center gap-1.5 rounded-full border border-border ps-1.5 pe-3 text-muted-foreground text-sm hover:bg-accent hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
        data-bot-chat-status=""
      >
        <BotPetAvatar pet={pet} state={state} size={22} animate={reaction !== null} />
        <BotChatWords text={label} />
      </button>
    </div>
  );
}

/** A reply from the bot: a bubble on the left, its text streaming in as it arrives. */
function BotReplyBubble({ row }: { row: Extract<TimelineRow, { kind: "message" }> }) {
  const ctx = use(TimelineRowCtx);
  // The reaction bar floats over the bubble, whichever control opens it.
  const bubbleRef = useRef<HTMLDivElement>(null);
  const bot = use(BotChatCtx)!;
  // The list holds a streaming reply's row while only its text grows.
  const liveText = useAssistantMessageText(
    row.message.streaming ? ctx.threadRef : null,
    row.projectedItem?.item.id,
  );
  const text = liveText ?? row.message.text;
  const enter = replyBubbleEntrance(row.message.id, row.message.createdAt);
  if (text.trim() === "") return null;
  return (
    <div
      className={cn(
        "group/bot-reply flex min-w-0 items-end gap-1",
        row.groupedWithNext ? "pb-1.5" : "pb-5",
      )}
    >
      <div
        className={cn(
          "relative min-w-0 max-w-[85%] rounded-2xl bg-foreground/[0.07] px-3.5 py-2.5 text-foreground dark:bg-foreground/[0.11]",
          row.groupedWithPrevious && "rounded-tl-md",
          row.groupedWithNext && "rounded-bl-md",
          // A tapback hangs off the bottom corner; this keeps it clear of what follows.
          "has-[>[data-bubble-tapback]]:mb-2",
        )}
        ref={(element) => {
          bubbleRef.current = element;
          enter(element);
        }}
        data-bot-reply-bubble=""
      >
        <MessageAuthorHeading>{bot.botName}</MessageAuthorHeading>
        <div data-thread-find-text="true">
          <AssistantCitationSource
            messageId={row.message.id}
            {...(ctx.threadRef ? { threadRef: ctx.threadRef } : {})}
            itemKey={row.id}
            request={ctx.citationRequest}
            listRef={ctx.listRef}
          >
            <ChatMarkdown
              text={text}
              cwd={ctx.markdownCwd}
              threadRef={ctx.threadRef ?? undefined}
              isStreaming={row.message.streaming}
              streamingId={row.message.id}
              lineBreaks={shouldPreserveAssistantLineBreaks(text)}
              skills={ctx.skills}
              headingLevelOffset={MESSAGE_HEADING_LEVEL}
              onRunShellCommand={ctx.onRunShellCommand}
              onImageExpand={ctx.onImageExpand}
            />
          </AssistantCitationSource>
        </div>
        {row.message.streaming || ctx.threadRef === null ? null : (
          <BotReplyTapback
            threadRef={ctx.threadRef}
            messageId={row.message.id}
            anchor={bubbleRef}
          />
        )}
      </div>
      {row.message.streaming ? null : (
        <span className="flex shrink-0 items-center opacity-0 transition-opacity focus-within:opacity-100 has-data-popup-open:opacity-100 group-hover/bot-reply:opacity-100 pointer-coarse:opacity-100">
          {ctx.threadRef === null ? null : (
            <BotMessageReactButton
              threadRef={ctx.threadRef}
              messageId={row.message.id}
              anchor={bubbleRef}
            />
          )}
          <MessageCopyButton text={text} size="icon-xs" variant="ghost" />
        </span>
      )}
    </div>
  );
}
