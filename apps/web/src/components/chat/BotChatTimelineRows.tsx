import { type BotChatActivity, sameBotChatActivity } from "@t3tools/shared/botChatActivity";
import {
  type BotId,
  type EnvironmentId,
  type MessageId,
  ThreadId,
  type TurnItemId,
} from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { resolveUserMessagePresentation } from "@t3tools/client-runtime/user-message";
import { shouldPreserveAssistantLineBreaks } from "@t3tools/shared/assistantInsights";
import {
  leadingReply,
  replaceComposerContextReferences,
  responseContextRecord,
} from "@t3tools/shared/composerContextReferences";
import { Link } from "@tanstack/react-router";
import { useGT, useMessages } from "gt-react";
import { createContext, memo, use, useRef, useState, type ReactNode, type RefObject } from "react";

import { type BotSessionStart, useBotReaction } from "../../state/bots";
import type { ChatMessage } from "../../types";
import { useAssistantMessageText, useQuietThreadShell } from "../../state/entities";
import { formatChatSeparatorTimestamp, formatUpcomingTimestamp } from "../../timestampFormat";
import { useDeadlinePassed } from "../../hooks/useDeadline";
import { captureAssistantMessageOpening } from "~/lib/assistantTextSelection";
import { ReplyIcon, RotateCcwIcon } from "~/lib/icons";
import { cn } from "~/lib/utils";
import { textDirection } from "~/textDirection";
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
import { Button } from "../ui/button";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { useCitationSourceLinkProps } from "./AssistantCitationChip";
import { AssistantCitationSource } from "./AssistantCitationSource";
import { MessageCopyButton } from "./MessageCopyButton";
import {
  TimelineRowCtx,
  type TimelineRow,
  type TimelineRowSharedState,
} from "./timelineRowContext";
import { MESSAGE_HEADING_LEVEL, MessageAuthorHeading } from "./TimelineRowParts";
import { RevertUserMessageButton, UserMessageContent } from "./TimelineUserMessageRow";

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
  /**
   * Sends words as their own message, replying to a selected passage when given, settling on
   * whether it went. False when it can't go.
   */
  readonly onSendReply?:
    | ((input: {
        readonly reply?: ResponseContextRecord | undefined;
        readonly text: string;
      }) => false | Promise<boolean>)
    | undefined;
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

/** A bubble's actions in one small pill beside it, shown on hover and always on touch. */
function BotBubbleActions({
  className,
  children,
}: {
  readonly className?: string;
  readonly children: ReactNode;
}) {
  return (
    <div
      className={cn(
        "flex shrink-0 items-center gap-0.5 rounded-full border border-border bg-background p-0.5 opacity-0 transition-opacity focus-within:opacity-100 has-data-popup-open:opacity-100 group-hover/bot-bubble:opacity-100 pointer-coarse:opacity-100",
        className,
      )}
    >
      {children}
    </div>
  );
}

/** Replies to the whole message, quoting its opening. */
function BotReplyButton({
  ctx,
  messageId,
  itemId,
  sourceRef,
  text,
  author,
}: {
  readonly ctx: TimelineRowSharedState;
  readonly messageId: MessageId;
  readonly itemId: TurnItemId | undefined;
  /** The message's rendered text, which the quote reads its opening from. */
  readonly sourceRef: RefObject<HTMLElement | null>;
  readonly text: string;
  readonly author?: "user";
}) {
  const gt = useGT();
  const { threadRef, onReplyToResponse } = ctx;
  if (threadRef === null || onReplyToResponse === undefined || itemId === undefined) return null;
  const reply = () => {
    const opening = captureAssistantMessageOpening(sourceRef.current, text);
    if (!opening) return;
    onReplyToResponse(
      responseContextRecord({
        citation: { version: 1, ...threadRef, messageId, ...opening },
        itemId,
        ...(author === undefined ? {} : { author }),
        subagents: [],
      }),
    );
  };
  const label = gt({ context: "verb, replies to a message" })`Reply`;
  return (
    <SharedTooltipTrigger
      render={
        <Button
          type="button"
          size="icon-xs-pill"
          variant="ghost-muted"
          aria-label={label}
          onClick={reply}
        />
      }
      label={label}
    >
      <ReplyIcon />
    </SharedTooltipTrigger>
  );
}

/** The message a reply answers, as a small muted bubble over the reply; it opens the source. */
function BotReplyQuote({ record }: { readonly record: ResponseContextRecord }) {
  const gt = useGT();
  const linkProps = useCitationSourceLinkProps(record.citation);
  return (
    <div className="flex justify-end pb-1">
      <Link
        {...linkProps}
        data-bot-reply-quote=""
        aria-label={gt`Go to the message this replies to: ${{ label: record.label }}`}
        dir={textDirection(record.citation.text)}
        className="line-clamp-2 max-w-[80%] rounded-2xl bg-foreground/[0.07] px-3 py-1.5 text-muted-foreground text-xs outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring dark:bg-foreground/[0.11]"
      >
        {record.citation.text.replace(/\s+/g, " ")}
      </Link>
    </div>
  );
}

function BotUserMessage({ row }: { row: Extract<TimelineRow, { kind: "message" }> }) {
  const ctx = use(TimelineRowCtx);
  const bodyRef = useRef<HTMLDivElement>(null);
  // A sent reply leads with the message it answers, which sits over the bubble instead.
  const lead = leadingReply(row.message.text, row.message.context);
  const shown = lead === null ? row : { ...row, message: { ...row.message, text: lead.text } };
  const plainText = replaceComposerContextReferences(
    shown.message.text,
    (reference) => reference.label,
  );
  const itemId = row.projectedItem?.sourceItemId;
  const { threadRef } = ctx;
  return (
    <div className="group/bot-bubble" ref={sentBubbleRef(row.message.id, row.message.createdAt)}>
      {lead === null ? null : <BotReplyQuote record={lead.reply} />}
      <UserMessageContent
        row={shown}
        bubbleOverlay={
          threadRef === null ? null : (
            <BotMessageTapback threadRef={threadRef} messageId={row.message.id} />
          )
        }
        renderBody={(body) =>
          threadRef === null ? (
            body
          ) : (
            <div ref={bodyRef} data-bot-reply-item={itemId} data-bot-reply-author="user">
              <AssistantCitationSource
                messageId={row.message.id}
                threadRef={threadRef}
                itemKey={row.id}
                request={ctx.citationRequest}
                listRef={ctx.listRef}
              >
                {body}
              </AssistantCitationSource>
            </div>
          )
        }
        actions={
          <BotBubbleActions className="absolute end-full bottom-0 me-1.5">
            <BotReplyButton
              ctx={ctx}
              messageId={row.message.id}
              itemId={itemId}
              sourceRef={bodyRef}
              text={plainText}
              author="user"
            />
            {typeof row.revertTurnCount === "number" ? (
              <RevertUserMessageButton
                turnCount={row.revertTurnCount}
                messageId={row.message.id}
                size="icon-xs-pill"
              />
            ) : null}
            {plainText.trim() ? (
              <MessageCopyButton text={plainText} size="icon-xs-pill" variant="ghost" />
            ) : null}
          </BotBubbleActions>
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
      {row.kind === "bot-status" ? (
        row.failed === undefined ? (
          <BotChatStatus activity={row.activity} streamingReply={row.streamingReply} />
        ) : (
          <BotChatFailed message={row.failed.message} />
        )
      ) : null}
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

/** The sessions the reply above is the latest about, each a pill that opens it. */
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
function BotChatStatus({
  activity,
  streamingReply,
}: {
  readonly activity: BotChatActivity | null;
  readonly streamingReply: Extract<TimelineRow, { kind: "bot-status" }>["streamingReply"];
}) {
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  // Once the bot stops, the line fades out what it last said, in the place it keeps.
  const [said, setSaid] = useState(activity);
  if (activity !== null && !sameBotChatActivity(activity, said)) setSaid(activity);
  const line = activity ?? said;
  // Reads the reply's text as its bubble does, so the two swap in one render.
  const liveText = useAssistantMessageText(
    streamingReply === undefined ? null : ctx.threadRef,
    streamingReply?.itemId,
  );
  const pet = useBotPet(bot.environmentId, bot.petId);
  const label = useBotChatActivityLabel(bot.environmentId, line ?? { kind: "thinking" });
  const reaction = useBotReaction(bot.environmentId, bot.botId);
  const state =
    reaction ??
    (line?.kind === "exploring" || line?.kind === "browsing"
      ? "searching"
      : line?.kind === "thinking" || line?.kind === "waiting"
        ? "thinking"
        : "working");
  if (streamingReply !== undefined && (liveText ?? streamingReply.text).trim() !== "") return null;
  return (
    <div className="pb-3">
      {line === null ? (
        <div className="h-8" />
      ) : (
        <div
          role={activity === null ? undefined : "status"}
          aria-label={activity === null ? undefined : label}
          aria-hidden={activity === null || undefined}
          className={cn(
            "t3-bot-pill-in flex h-8 w-fit items-center gap-1.5 rounded-full border border-border ps-1.5 pe-3 text-muted-foreground text-sm",
            activity === null && "t3-bot-pill-out",
          )}
          data-bot-chat-status={activity === null ? undefined : ""}
        >
          <BotPetAvatar pet={pet} state={state} size={22} animate={reaction !== null} />
          <BotChatWords text={label} />
        </div>
      )}
    </div>
  );
}

/**
 * The user's message as words to send again: its reply quote goes with it, any other reference
 * reads as its label. None for a message that was not the user's own words, or carried files.
 */
function botChatRetryInput(
  message: ChatMessage,
): { readonly text: string; readonly reply?: ResponseContextRecord } | null {
  const { text, attribution } = resolveUserMessagePresentation(message);
  if (attribution !== null || (message.attachments?.length ?? 0) > 0) return null;
  const replied = leadingReply(text, message.context);
  const words = replaceComposerContextReferences(replied?.text ?? text, (ref) => ref.label).trim();
  if (words === "") return null;
  return replied === null ? { text: words } : { text: words, reply: replied.reply };
}

/**
 * Where the status line was when the run failed: the pet, that the bot could not answer, why
 * when the thread says, and the user's message sent again in one click.
 */
function BotChatFailed({ message }: { readonly message: ChatMessage }) {
  const gt = useGT();
  const m = useMessages();
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  const pet = useBotPet(bot.environmentId, bot.petId);
  const runtime = useQuietThreadShell(ctx.threadRef)?.runtime;
  const limited = runtime?.lastErrorClass === "usage_limit";
  const resetAt = limited ? (runtime.usageLimitResetAt ?? null) : null;
  const resetPassed = useDeadlinePassed(resetAt === null ? null : Date.parse(resetAt));
  const [retrying, setRetrying] = useState(false);
  // Worded as the thread's timeline words the limit, in the viewer's zone.
  const timeZone = new Intl.DateTimeFormat().resolvedOptions().timeZone;
  const resetTime =
    resetAt === null
      ? null
      : `${formatUpcomingTimestamp(resetAt, ctx.timestampFormat, undefined, timeZone, m)} (${timeZone})`;
  const reason = !limited
    ? null
    : resetTime === null
      ? gt`Usage limit reached.`
      : gt`Usage limit reached. Retry after ${{ resetTime }}.`;
  const retryInput = botChatRetryInput(message);
  const send = bot.onSendReply;
  // A limit that has not reset would fail the same way.
  const canRetry =
    ctx.canOperateThread &&
    send !== undefined &&
    retryInput !== null &&
    !(limited && resetAt !== null && !resetPassed);
  const retry = async () => {
    if (send === undefined || retryInput === null) return;
    setRetrying(true);
    await send(retryInput);
    setRetrying(false);
  };
  return (
    <div className="flex flex-col items-start gap-2 pb-3">
      <div
        role="status"
        className="t3-bot-pill-in flex h-8 w-fit items-center gap-1.5 rounded-full border border-border ps-1.5 pe-3 text-muted-foreground text-sm"
      >
        <BotPetAvatar pet={pet} state="oops" size={22} animate={false} />
        <span>{gt`${{ name: bot.botName }} could not answer`}</span>
      </div>
      {reason === null ? null : <p className="px-1 text-muted-foreground text-xs">{reason}</p>}
      {canRetry ? (
        <Button
          type="button"
          size="xs"
          variant="outline"
          disabled={retrying}
          onClick={() => void retry()}
        >
          <RotateCcwIcon />
          {gt`Try again`}
        </Button>
      ) : null}
    </div>
  );
}

/** A reply from the bot: a bubble on the left, its text streaming in as it arrives. */
function BotReplyBubble({ row }: { row: Extract<TimelineRow, { kind: "message" }> }) {
  const ctx = use(TimelineRowCtx);
  // The reaction bar floats over the bubble, whichever control opens it.
  const bubbleRef = useRef<HTMLDivElement>(null);
  const textRef = useRef<HTMLDivElement>(null);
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
        "group/bot-bubble flex min-w-0 items-end gap-1.5",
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
        <div
          ref={textRef}
          data-thread-find-text="true"
          // A streaming reply takes no selection reply; its text is still changing.
          data-bot-reply-item={row.message.streaming ? undefined : row.projectedItem?.sourceItemId}
        >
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
        <BotBubbleActions>
          {ctx.threadRef === null ? null : (
            <BotMessageReactButton
              threadRef={ctx.threadRef}
              messageId={row.message.id}
              anchor={bubbleRef}
            />
          )}
          <BotReplyButton
            ctx={ctx}
            messageId={row.message.id}
            itemId={row.projectedItem?.sourceItemId}
            sourceRef={textRef}
            text={text}
          />
          <MessageCopyButton text={text} size="icon-xs-pill" variant="ghost" />
        </BotBubbleActions>
      )}
    </div>
  );
}
