import type { MessageId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { shouldPreserveAssistantLineBreaks } from "@t3tools/shared/assistantInsights";
import {
  leadingReply,
  replaceComposerContextReferences,
  responseContextRecord,
} from "@t3tools/shared/composerContextReferences";
import { Link } from "@tanstack/react-router";
import { useGT, useMessages } from "gt-react";
import { memo, use, useRef, type ReactNode, type RefObject } from "react";

import { useAssistantMessageText } from "../../state/entities";
import {
  formatChatSeparatorTimestamp,
  formatChatTimestampTooltip,
  formatShortTimestamp,
} from "../../timestampFormat";
import { captureAssistantMessageOpening } from "~/lib/assistantTextSelection";
import { ReplyIcon } from "~/lib/icons";
import { cn } from "~/lib/utils";
import { textDirection } from "~/textDirection";
import ChatMarkdown from "../ChatMarkdown";
import {
  BotMessageReactButton,
  BotMessageTapback,
  BotReplyTapback,
} from "../bots/BotMessageReactions";
import { BotOkCardView } from "../bots/BotOkCard";
import { BotSessionPills } from "../bots/BotSessionPill";
import { replyBubbleEntrance, sentBubbleRef } from "../bots/botChatMotion";
import { Button } from "../ui/button";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { useCitationSourceLinkProps } from "./AssistantCitationChip";
import { AssistantCitationSource } from "./AssistantCitationSource";
import { BotChatCtx } from "./botChatContext";
import { BotChatChoices, BotChatExtraRow, BotChatStatus, BotReplyFailed } from "./BotChatEventRows";
import { MessageCopyButton } from "./MessageCopyButton";
import {
  TimelineRowCtx,
  type TimelineRow,
  type TimelineRowSharedState,
} from "./timelineRowContext";
import { MESSAGE_HEADING_LEVEL, MessageAuthorHeading } from "./TimelineRowParts";
import { RevertUserMessageButton, UserMessageContent } from "./TimelineUserMessageRow";

type BotChatRowKind =
  | "message"
  | "bot-time"
  | "bot-status"
  | "bot-ok"
  | "bot-sessions"
  | "bot-extra"
  | "bot-choices";

/** The rows a bot's chat draws itself; the rest (published pages, apps) draw as in any thread. */
export function isBotChatRow(
  row: TimelineRow,
): row is Extract<TimelineRow, { kind: BotChatRowKind }> {
  return (
    row.kind === "message" ||
    row.kind === "bot-time" ||
    row.kind === "bot-status" ||
    row.kind === "bot-ok" ||
    row.kind === "bot-sessions" ||
    row.kind === "bot-extra" ||
    row.kind === "bot-choices"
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

/** When a message was sent, its day in the tooltip. Shows with the hover actions, where there is room. */
function BotBubbleTime({
  at,
  timestampFormat,
}: {
  readonly at: string;
  readonly timestampFormat: TimelineRowSharedState["timestampFormat"];
}) {
  const m = useMessages();
  return (
    <SharedTooltipTrigger
      render={
        <time
          dateTime={at}
          className="px-1.5 text-2xs whitespace-nowrap text-muted-foreground tabular-nums max-sm:hidden pointer-coarse:hidden"
        />
      }
      label={formatChatTimestampTooltip(at, timestampFormat, m)}
    >
      {formatShortTimestamp(at, timestampFormat)}
    </SharedTooltipTrigger>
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
            <BotBubbleTime at={row.message.createdAt} timestampFormat={ctx.timestampFormat} />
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
  const gt = useGT();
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
          <BotChatStatus step={row.step} streamingReply={row.streamingReply} />
        ) : (
          <BotReplyFailed runId={row.failed.runId} message={row.failed.message} />
        )
      ) : null}
      {row.kind === "bot-ok" ? <BotOkCardRow card={row.card} /> : null}
      {row.kind === "bot-sessions" ? <BotSessionsRow refs={row.refs} /> : null}
      {row.kind === "bot-extra" ? <BotChatExtraRow extra={row.extra} /> : null}
      {row.kind === "bot-choices" ? <BotChatChoices choices={row.choices} /> : null}
      {row.kind === "message" && row.message.role === "user" ? (
        <div className={row.groupedWithNext ? "pb-1" : "pb-3"}>
          <BotUserMessage row={row} />
          {row.seen === true ? (
            <p className="pt-1 pe-1 text-end text-muted-foreground text-xs">
              {gt({ context: "the bot has read the user's message" })`Seen`}
            </p>
          ) : null}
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
          <BotBubbleTime at={row.message.updatedAt} timestampFormat={ctx.timestampFormat} />
        </BotBubbleActions>
      )}
    </div>
  );
}
