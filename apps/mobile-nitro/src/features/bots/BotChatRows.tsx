import { useAtomValue } from "@effect/atom-react";
import type { BotMessageReactionTarget } from "@t3tools/client-runtime/state/bot-message-reactions";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  resolveUserMessageFileCards,
  resolveUserMessagePresentation,
  splitUserMessageFileQuotes,
  withoutVoiceReferences,
} from "@t3tools/client-runtime/user-message";
import type { ThreadFeedEntry } from "@t3tools/client-runtime/work-log/thread-feed";
import {
  type EnvironmentId,
  MessageId,
  type RunId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import { type BotOkCard, botMessageBody } from "@t3tools/contracts/bot";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import {
  assistantCitationsToPlainText,
  collectAssistantCitations,
} from "@t3tools/shared/assistantCitations";
import { type BotChatActivity, botChatActivity } from "@t3tools/shared/botChatActivity";
import { botReplyExcerpt } from "@t3tools/shared/botNotifications";
import {
  leadingReply,
  replaceComposerContextReferences,
} from "@t3tools/shared/composerContextReferences";
import { voiceMessageDuration } from "@t3tools/shared/speech";
import { msg } from "gt-i18n";
import {
  createContext,
  memo,
  type ReactNode,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { AnimationCurve, type Corner, Text, View, type ViewRef } from "nitro-ui-renderer";
import type { View as NativeView } from "nitro-ui-renderer/hybrids";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { copyText } from "../../platform/native.ts";
import type { DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, environmentBots, useBotForThread } from "../../state/bots.ts";
import { useOptionalAtomValue } from "../../state/optionalAtom.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { useDeadlinePassed } from "../../state/threadList.ts";
import { environmentThreadDetails, environmentThreadShells } from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { ContextMenu, type MenuEntry } from "../../ui/ContextMenu.tsx";
import { type EnterMotion, EnterView } from "../../ui/enterMotion.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { impactHaptic, shareText } from "../../ui/uikit.ts";
import { EmbedWidthContext, useTimelineEmbedWidth } from "../thread/embedWidth.ts";
import { GuestBubbleTint, GuestMessageName } from "../thread/guestMessageStyle.tsx";
import {
  AttachmentFileCard,
  AttachmentImage,
  isImageAttachment,
  isMediaAttachment,
  UserMessageMedia,
} from "../thread/MessageAttachments.tsx";
import { MessageMarkdown } from "../thread/MessageMarkdown.tsx";
import {
  AssistantMarkdown,
  Chevron,
  noStreamingText,
  shortDateTimeFormat,
  UserMessageBubbleContent,
  useTimelineActions,
} from "../thread/Timeline.tsx";
import { useThreadLinkPress } from "../thread/MessageMarkdown.tsx";
import { inlineReferencedAttachmentIds, userMessageMarkdown } from "../thread/userMessageText.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import type { BotChatExtraRow } from "./botChatFeed.ts";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotNoteBubble } from "./BotNoteBubble.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useBotScreenActive } from "./botPresence.ts";
import {
  menuReaction,
  pickBotReaction,
  reactionAuthor,
  reactionMenuEntries,
  useBotReactions,
} from "./botReactions.ts";
import { useOpenBotPage } from "./botRoutes.ts";
import { BotSessionPills } from "./BotSessionPills.tsx";
import { messageReplyRecord } from "./messageReply.ts";
import { useBotPet } from "./petSprites.ts";
import { takeFlash, takeRowEntrance, takeSendFlight } from "./sendFlight.ts";
import { SwipeToReply } from "./SwipeToReply.tsx";

/** What a bot's chat needs beside its rows; null in any other thread. */
export interface BotChat {
  readonly entry: EnvironmentBot;
  /** Starts a reply to a message; absent when this session cannot send. */
  readonly onReply: ((record: ResponseContextRecord) => void) | undefined;
  /** Sends the user's words again after a failed run; absent when they cannot be sent. */
  readonly onRetry: ((text: string) => Promise<unknown>) | undefined;
  /** Scrolls to the message a quote names. */
  readonly onJump: (messageId: MessageId) => void;
}
export const BotChatContext = createContext<BotChat | null>(null);

function useBotChat(): BotChat {
  const chat = useContext(BotChatContext);
  if (chat === null) throw new Error("Bot chat rows render inside BotChatContext");
  return chat;
}

/** A message of the chat, with what its place among the others changes. */
export interface BotMessageRow {
  readonly entry: Extract<ThreadFeedEntry, { type: "message" | "sent-message" }>;
  readonly groupedWithPrevious: boolean;
  readonly groupedWithNext: boolean;
  /** An agent's message, folded to one line until opened. */
  readonly expanded: boolean;
  /** The flash a quote's jump gave this message, or 0. */
  readonly flash: number;
}

const BUBBLE_RADIUS = 20;
const GROUPED_CORNER_RADIUS = 6;
const GUTTER = 16;
const REPLY_BUBBLE_SHARE = 0.92;
const USER_BUBBLE_SHARE = 0.8;
const BUBBLE_PADDING = { paddingLeft: 14, paddingRight: 14, paddingTop: 10, paddingBottom: 10 };

const PILL_ENTERS: EnterMotion = { duration: 0.18, scale: 0.9, originX: 0 };
const REPLY_ENTERS: EnterMotion = {
  duration: 0.2,
  translateY: 10,
  scale: 0.96,
  originX: 0,
  originY: 1,
};
const SENT_ENTERS: EnterMotion = { duration: 0.2, translateY: 10 };
const QUOTE_ENTERS: EnterMotion = { duration: 0.14, delay: 0.26, translateY: 6 };
const SEEN_ENTERS: EnterMotion = { duration: 0.15, delay: 0.15 };
const always = (motion: EnterMotion) => () => motion;

/**
 * Messages in a run share tighter corners on their side. A view has one corner radius, so a patch
 * with the smaller one sits over the round corner.
 */
function TightCorner(props: { readonly corner: Corner; readonly color: string }) {
  const { corner } = props;
  return (
    <View
      isUserInteractionEnabled={false}
      layout={{
        position: "absolute",
        width: BUBBLE_RADIUS,
        height: BUBBLE_RADIUS,
        ...(corner.startsWith("top") ? { top: 0 } : { bottom: 0 }),
        ...(corner.endsWith("Left") ? { left: 0 } : { right: 0 }),
      }}
      style={{
        background: props.color,
        cornerRadius: GROUPED_CORNER_RADIUS,
        maskedCorners: [corner],
      }}
    />
  );
}

/** One background flash behind a message a quote jumped to. */
function MessageFlash(props: { readonly flash: number }) {
  const theme = useTheme();
  const viewRef = useRef<ViewRef | null>(null);
  useLayoutEffect(() => {
    const view = viewRef.current;
    if (view === null || !takeFlash(props.flash)) return;
    let stop: (() => void) | undefined;
    // An animation started before the view's first layout does not show.
    const frame = requestAnimationFrame(() => {
      view.opacity = 1;
      const animator = view.animate(0.6, AnimationCurve.EaseOut, () => {
        view.opacity = 0;
      });
      animator.startAnimation(0.15);
      // `true`, or iOS aborts the app when the stopped animator is garbage collected.
      stop = () => animator.stopAnimation(true);
    });
    return () => {
      cancelAnimationFrame(frame);
      stop?.();
    };
  }, [props.flash]);
  if (props.flash === 0) return null;
  return (
    <View
      ref={viewRef}
      isUserInteractionEnabled={false}
      layout={{ position: "absolute", top: -4, left: -4, right: -4, bottom: -4 }}
      style={{ background: theme.update, cornerRadius: 24, opacity: 0 }}
    />
  );
}

/** A message's reactions as a badge on its bubble's bottom corner; a tap says who left them. */
function ReactionBadge(props: {
  readonly entry: EnvironmentBot;
  readonly target: BotMessageReactionTarget;
  readonly side: "start" | "end";
}) {
  const theme = useTheme();
  const m = useMessages();
  const { pills, canReact } = useBotReactions(props.target);
  if (pills.length === 0) return null;
  return (
    <View
      layout={{
        alignSelf: props.side === "start" ? "flex-start" : "flex-end",
        flexDirection: "row",
        alignItems: "center",
        gap: 2,
        height: 24,
        // Over the bubble's edge while still taking room, so the next row clears it.
        marginTop: -10,
        marginLeft: 12,
        marginRight: 12,
        paddingLeft: 6,
        paddingRight: 6,
        borderWidth: 2,
      }}
      style={{ background: theme.botBubble, borderColor: theme.screen, cornerRadius: 12 }}
    >
      {pills.map((pill) => (
        <Text key={pill.emoji} fontSize={13}>
          {pill.emoji}
        </Text>
      ))}
      <MenuOverlay
        accessibilityTitle={m(msg("Reactions"))}
        items={pills.map((pill) => ({
          id: pill.emoji,
          title: `${pill.emoji}  ${reactionAuthor(pill, props.entry, m)}`,
          ...(canReact && pill.byUser
            ? {
                subtitle: m(msg({ context: "verb, takes back the user's own reaction" })`Remove`),
              }
            : {}),
          group: m(msg("Reactions")),
          on: pill.byUser,
        }))}
        onSelect={(emoji) => {
          if (canReact && pills.some((pill) => pill.emoji === emoji && pill.byUser)) {
            void pickBotReaction(props.entry, props.target, emoji, m);
          }
        }}
      />
    </View>
  );
}

/** The bubble itself: a long press lifts it into a menu with quick emoji and its actions. */
function MessageBubble(props: {
  readonly entry: EnvironmentBot;
  readonly tone: "bot" | "user";
  readonly row: Pick<BotMessageRow, "groupedWithPrevious" | "groupedWithNext">;
  /** What Copy writes: the message as sent. Empty for one without words. */
  readonly text: string;
  readonly target: BotMessageReactionTarget | null;
  readonly onReply: (() => void) | undefined;
  readonly maxWidth: number;
  readonly padded?: boolean;
  readonly children: ReactNode;
}) {
  const { target, text } = props;
  const theme = useTheme();
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const { threadRef } = useTimelineActions();
  const user = props.tone === "user";
  const background = user ? theme.botChatUserBubble : theme.botBubble;
  // The user reacts to the bot's messages; the bot reacts to the user's.
  const reactable = !user && target !== null ? target : null;
  const items = (): ReadonlyArray<MenuEntry> => [
    ...(reactable === null ? [] : reactionMenuEntries(reactable, m)),
    ...(props.onReply === undefined
      ? []
      : [
          {
            id: "reply",
            title: m(msg({ context: "verb, answers a chat message" })`Reply`),
            systemImage: "arrow.uturn.backward",
          },
        ]),
    ...(text === ""
      ? []
      : [
          { id: "copy", title: m(msg("Copy")), systemImage: "doc.on.doc" },
          { id: "select", title: m(msg("Select text")), systemImage: "text.alignleft" },
          {
            id: "share",
            title: m(msg({ context: "verb, opens the share sheet" })`Share`),
            systemImage: "square.and.arrow.up",
          },
        ]),
  ];
  const onSelect = (id: string) => {
    const reaction = reactable === null ? null : menuReaction(id);
    if (reactable !== null && reaction !== null) {
      if (reaction === "more") {
        navigation.push("BotReactions", { ...threadRef, messageId: reactable.messageId });
      } else void pickBotReaction(props.entry, reactable, reaction.emoji, m);
    } else if (id === "reply") props.onReply?.();
    else if (id === "copy") copyText(text);
    else if (id === "select") navigation.push("BotMessageText", { ...threadRef, text });
    else if (id === "share") shareText(botReplyExcerpt(text, Number.POSITIVE_INFINITY) ?? text);
  };
  return (
    <ContextMenu
      items={items}
      onSelect={onSelect}
      layout={{
        alignSelf: user ? "flex-end" : "flex-start",
        maxWidth: props.maxWidth,
        gap: 8,
        ...(props.padded === false ? {} : BUBBLE_PADDING),
      }}
      style={props.padded === false ? {} : { background, cornerRadius: BUBBLE_RADIUS }}
    >
      {props.padded === false || !props.row.groupedWithPrevious ? null : (
        <TightCorner corner={user ? "topRight" : "topLeft"} color={background} />
      )}
      {props.padded === false || !props.row.groupedWithNext ? null : (
        <TightCorner corner={user ? "bottomRight" : "bottomLeft"} color={background} />
      )}
      {props.children}
    </ContextMenu>
  );
}

const REPLY_ROW_LAYOUT = { paddingLeft: GUTTER, paddingRight: GUTTER } as const;
const gapAfter = (row: Pick<BotMessageRow, "groupedWithNext">) =>
  row.groupedWithNext ? rem(0.25) : rem(0.75);

/** The bot's words as a bubble on the left: a message, or what it sent with `send_to_user`. */
export const BotReplyRow = memo(function BotReplyRow(props: { readonly row: BotMessageRow }) {
  const { row } = props;
  const { entry } = row;
  const { entry: bot, onReply } = useBotChat();
  const { threadRef, onUseArtifactTemplate } = useTimelineActions();
  const theme = useTheme();
  const active = useBotScreenActive();
  const message = entry.type === "message" ? entry.message : null;
  const itemId = message?.projectedItem?.item.id;
  const liveText = useAtomValue(
    message?.streaming === true && itemId !== undefined
      ? environmentThreadDetails.assistantMessageTextAtom(threadRef, itemId)
      : noStreamingText,
  );
  const views = useState(() => new Map<string, NativeView>())[0];
  const maxWidth = Math.floor(useTimelineEmbedWidth() * REPLY_BUBBLE_SHARE);
  const innerWidth = maxWidth - BUBBLE_PADDING.paddingLeft - BUBBLE_PADDING.paddingRight;
  const text = entry.type === "sent-message" ? entry.text : (liveText ?? entry.message.text);
  const attachments = message?.attachments ?? [];
  const hasText = text.trim() !== "";
  const messageId = entry.type === "sent-message" ? MessageId.make(entry.itemId) : entry.message.id;
  const replyItemId =
    entry.type === "sent-message"
      ? entry.itemId
      : message?.streaming === true
        ? undefined
        : message?.projectedItem?.sourceItemId;
  const enters = () => {
    if (!takeRowEntrance(entry.id)) return null;
    // One tap per answer, and only where the user is looking.
    if (active && !row.groupedWithPrevious) impactHaptic();
    return REPLY_ENTERS;
  };
  if (!hasText && attachments.length === 0) return null;
  const reply =
    onReply !== undefined && replyItemId !== undefined && hasText
      ? () => {
          const record = messageReplyRecord({
            threadRef,
            messageId,
            itemId: replyItemId,
            markdown: text,
          });
          if (record !== null) onReply(record);
        }
      : undefined;
  const target =
    message === null || message.streaming ? null : { ...threadRef, messageId: message.id };
  return (
    <EnterView
      motion={enters}
      motionKey={entry.id}
      layout={{ ...REPLY_ROW_LAYOUT, paddingBottom: gapAfter(row) }}
    >
      <SwipeToReply onReply={reply} layout={{ alignItems: "flex-start" }}>
        <MessageFlash flash={row.flash} />
        <EmbedWidthContext.Provider value={innerWidth}>
          <MessageBubble
            entry={bot}
            tone="bot"
            row={row}
            text={text}
            target={target}
            onReply={reply}
            maxWidth={maxWidth}
          >
            {hasText ? (
              <AssistantMarkdown
                text={text}
                inBubble
                streaming={message?.streaming === true}
                mediaSizes={message?.mediaSizes}
                reply={message?.projectedItem}
                onUseTemplate={onUseArtifactTemplate}
              />
            ) : null}
            {attachments.map((attachment) =>
              isImageAttachment(attachment) ? (
                <AttachmentImage
                  key={attachment.id}
                  threadRef={threadRef}
                  attachment={attachment}
                  gallery={attachments.filter(isImageAttachment)}
                  views={views}
                  fitWidth={innerWidth}
                  cornerRadius={14}
                  background={theme.subtle}
                />
              ) : (
                <AttachmentFileCard
                  key={attachment.id}
                  threadRef={threadRef}
                  attachment={attachment}
                  maxWidth={innerWidth}
                />
              ),
            )}
          </MessageBubble>
        </EmbedWidthContext.Provider>
        {target === null ? null : <ReactionBadge entry={bot} target={target} side="start" />}
      </SwipeToReply>
    </EnterView>
  );
});

/** A just-sent message rises out of the composer into its place. */
function useSentEntrance(rowId: string) {
  const [view, setView] = useState<ViewRef | null>(null);
  const enters = (): EnterMotion | null => {
    if (!takeRowEntrance(rowId)) return null;
    const from = takeSendFlight();
    if (from === null || view === null) return SENT_ENTERS;
    const to = view.getFrameInWindow();
    // Off screen, or already where the composer is: nothing to travel.
    if (to.height === 0 || from.y <= to.y) return SENT_ENTERS;
    return { duration: 0.42, damping: 0.86, translateY: from.y - to.y, opaque: true };
  };
  return { setView, enters };
}

/** The user's own message on the right, or one another agent or guest sent into the chat. */
export const BotUserRow = memo(function BotUserRow(props: {
  readonly row: BotMessageRow & {
    readonly entry: Extract<ThreadFeedEntry, { type: "message" }>;
  };
}) {
  const { row } = props;
  const { message } = row.entry;
  const { entry: bot, onReply, onJump } = useBotChat();
  const { threadRef } = useTimelineActions();
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const bubbleViews = useState(() => new Map<string, NativeView>())[0];
  const { setView, enters } = useSentEntrance(row.entry.id);
  const embedWidth = useTimelineEmbedWidth();
  const maxWidth = Math.floor(embedWidth * USER_BUBBLE_SHARE);
  const presentation = resolveUserMessagePresentation(message);
  if (presentation.attribution === "agent") return <AgentMessage row={row} />;
  // A reply leads with the message it answers, shown as a quote over its text.
  const lead = leadingReply(presentation.text, message.context);
  const attachments = message.attachments ?? [];
  const body = splitUserMessageFileQuotes(
    withoutVoiceReferences(lead?.text ?? presentation.text, message.context, attachments),
    message.context?.records,
  );
  const citations = collectAssistantCitations(body.text);
  const labelled = replaceComposerContextReferences(
    body.text,
    (reference) => reference.label || reference.kind,
  );
  const shown = citations.length > 0 ? assistantCitationsToPlainText(labelled) : labelled;
  const text = shown.trim();
  const standalone = presentation.attribution !== "guest";
  const media = standalone ? attachments.filter(isMediaAttachment) : [];
  const fileCards = standalone
    ? resolveUserMessageFileCards({
        text: presentation.text,
        attachments,
        context: message.context,
      })
    : null;
  const bubbleAttachments =
    fileCards !== null
      ? []
      : attachments.filter((attachment) => !(standalone && isMediaAttachment(attachment)));
  const hasBubble =
    fileCards === null &&
    (text !== "" || bubbleAttachments.length > 0 || citations.length > 0 || body.quotes.length > 0);
  const voiceOnly =
    text === "" &&
    body.quotes.length === 0 &&
    bubbleAttachments.length > 0 &&
    bubbleAttachments.every((attachment) => voiceMessageDuration(attachment) !== null);
  // The server's acknowledgement gives the message the item id a reply points at.
  const itemId = message.projectedItem?.sourceItemId;
  const reply =
    onReply !== undefined &&
    itemId !== undefined &&
    presentation.attribution === null &&
    text !== ""
      ? () => {
          const record = messageReplyRecord({
            threadRef,
            messageId: message.id,
            itemId,
            markdown: text,
            author: "user",
          });
          if (record !== null) onReply(record);
        }
      : undefined;
  return (
    <View layout={{ ...REPLY_ROW_LAYOUT, paddingBottom: gapAfter(row) }}>
      <SwipeToReply onReply={reply} layout={{ alignItems: "flex-end", gap: 4 }}>
        <MessageFlash flash={row.flash} />
        {presentation.attribution === "t3code" ? (
          <Text fontSize={size("micro")} fontWeight="medium" color={theme.muted}>
            {m(msg("Sent by T3 Code"))}
          </Text>
        ) : presentation.attribution === "guest" ? (
          <GuestMessageName name={presentation.guestName ?? m(msg("Guest"))} />
        ) : null}
        {lead === null ? null : (
          <EnterView motion={always(QUOTE_ENTERS)} motionKey={row.entry.id}>
            <SentReplyQuote reply={lead.reply} maxWidth={maxWidth} onJump={onJump} />
          </EnterView>
        )}
        {media.length > 0 ? (
          <UserMessageMedia threadRef={threadRef} attachments={media} maxWidth={maxWidth} />
        ) : null}
        {fileCards?.map((attachment) => (
          <AttachmentFileCard
            key={attachment.id}
            threadRef={threadRef}
            attachment={attachment}
            maxWidth={maxWidth}
            download
          />
        ))}
        {hasBubble ? (
          <View ref={setView}>
            <EnterView motion={enters} motionKey={row.entry.id}>
              <MessageBubble
                entry={bot}
                tone="user"
                row={row}
                text={shown}
                target={null}
                onReply={reply}
                maxWidth={maxWidth}
                padded={!voiceOnly}
              >
                {presentation.attribution === "guest" ? <GuestBubbleTint /> : null}
                <UserMessageBubbleContent
                  threadRef={threadRef}
                  citations={citations}
                  bubbleAttachments={bubbleAttachments}
                  inlineAttachmentIds={inlineReferencedAttachmentIds(message)}
                  bubbleViews={bubbleViews}
                  mediaWidth={maxWidth}
                  markdown={text === "" ? null : userMessageMarkdown(body.text, shown)}
                  text={text}
                  shown={shown}
                  quotes={body.quotes}
                  hasMenu
                  reply={message.projectedItem}
                />
              </MessageBubble>
            </EnterView>
          </View>
        ) : null}
        <ReactionBadge entry={bot} target={{ ...threadRef, messageId: message.id }} side="end" />
      </SwipeToReply>
    </View>
  );
});

/** The message a sent reply answers, a small bubble over the reply's own. Tapping it goes there. */
function SentReplyQuote(props: {
  readonly reply: ResponseContextRecord;
  readonly maxWidth: number;
  readonly onJump: (messageId: MessageId) => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const { citation } = props.reply;
  return (
    <Pressable
      onPress={() => props.onJump(citation.messageId)}
      layout={{
        maxWidth: props.maxWidth,
        paddingLeft: 12,
        paddingRight: 12,
        paddingTop: 6,
        paddingBottom: 6,
      }}
      style={{ background: theme.subtle, cornerRadius: 16 }}
    >
      <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={2}>
        {citation.text.replace(/\s+/g, " ").trim()}
      </Text>
    </Pressable>
  );
}

/** Another agent's message, folded to one line so the user's own stay easy to find. */
function AgentMessage(props: {
  readonly row: BotMessageRow & {
    readonly entry: Extract<ThreadFeedEntry, { type: "message" }>;
  };
}) {
  const { row } = props;
  const { message } = row.entry;
  const { threadRef, toggleRow, workspaceRoot } = useTimelineActions();
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const senderRef: ScopedThreadRef | null =
    message.linkedSender !== undefined
      ? {
          environmentId: message.linkedSender.environmentId,
          threadId: message.linkedSender.threadId,
        }
      : message.senderThreadId === undefined
        ? null
        : { environmentId: threadRef.environmentId, threadId: message.senderThreadId };
  const senderBot = useBotForThread(senderRef);
  const senderTitle = useOptionalAtomValue(
    senderRef === null ? null : environmentThreadShells.quietThreadShellAtom(senderRef),
  )?.title.trim();
  const label =
    senderBot !== null
      ? m(msg({ context: "a message sent by another bot" })`From ${{ name: senderBot.bot.name }}`)
      : senderTitle || message.linkedSender?.title?.trim() || m(msg("Agent"));
  // A bot's message opens with a header for the agent; the row shows its text.
  const text = botMessageBody(resolveUserMessagePresentation(message).text).trim();
  const summary = botReplyExcerpt(text, 120) ?? "";
  const width = Math.floor(useTimelineEmbedWidth() * USER_BUBBLE_SHARE);
  return (
    <View layout={{ ...REPLY_ROW_LAYOUT, alignItems: "flex-end", paddingBottom: gapAfter(row) }}>
      <View
        layout={row.expanded ? { width } : { maxWidth: width }}
        style={{ background: theme.botChatUserBubble, cornerRadius: BUBBLE_RADIUS }}
      >
        <Pressable
          onPress={() => toggleRow(row.entry.id)}
          layout={{
            minHeight: 40,
            flexDirection: "row",
            alignItems: "center",
            gap: 6,
            paddingLeft: 14,
            paddingRight: 14,
          }}
        >
          <Icon name="bubble.left.and.bubble.right" size={14} color={theme.iconSubtle} />
          <Text
            fontSize={size("footnote")}
            fontWeight="medium"
            color={theme.userBubbleForeground}
            numberOfLines={1}
            layout={{ flexShrink: 0 }}
          >
            {label}
          </Text>
          <Text
            fontSize={size("footnote")}
            color={theme.userBubbleForegroundMuted}
            numberOfLines={1}
            layout={row.expanded ? { flex: 1, minWidth: 0 } : { flexShrink: 1, minWidth: 0 }}
          >
            {row.expanded ? "" : summary}
          </Text>
          <Chevron expanded={row.expanded} collapsed="down" size={11} />
        </Pressable>
        {row.expanded && text !== "" ? (
          <View layout={{ paddingLeft: 14, paddingRight: 14, paddingBottom: 12 }}>
            <MessageMarkdown
              threadRef={threadRef}
              workspaceRoot={workspaceRoot}
              text={text}
              variant="userBubble"
            />
          </View>
        ) : null}
      </View>
    </View>
  );
}

/** A row the chat adds between its messages. */
export const BotChatExtra = memo(function BotChatExtra(props: { readonly row: BotChatExtraRow }) {
  const { row } = props;
  const { threadRef, workspaceRoot } = useTimelineActions();
  const chat = useContext(BotChatContext);
  if (row.type === "bot-note") {
    return (
      <BotNoteBubble
        note={row.note}
        environmentId={threadRef.environmentId}
        body={
          <MessageMarkdown
            threadRef={threadRef}
            workspaceRoot={workspaceRoot}
            text={row.note.text}
          />
        }
      />
    );
  }
  if (chat === null) return null;
  switch (row.type) {
    case "bot-time":
      return <ChatTime createdAt={row.createdAt} />;
    case "bot-seen":
      return <ChatSeen rowId={row.id} />;
    case "bot-status":
      return <ChatStatus runId={row.runId} entry={chat.entry} />;
    case "bot-failed":
      return <ChatFailed rowId={row.id} chat={chat} retryText={row.retryText} />;
    case "bot-sessions":
      return <ChatSessions entry={chat.entry} refs={row.refs} />;
    case "bot-ok":
      return <OkCard card={row.card} environmentId={threadRef.environmentId} />;
  }
});

function ChatSessions(props: {
  readonly entry: EnvironmentBot;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
}) {
  const openPage = useOpenBotPage();
  return (
    <BotSessionPills
      environmentId={props.entry.environmentId}
      botId={props.entry.bot.id}
      refs={props.refs}
      onShowAll={() => openPage("BotSessions", props.entry)}
    />
  );
}

// One formatter per locale; Hermes pays tens of milliseconds to build one.
const formatters = new Map<string, Intl.DateTimeFormat>();
function formatter(locale: string, key: string, options: Intl.DateTimeFormatOptions) {
  const cacheKey = `${key}:${locale}`;
  let cached = formatters.get(cacheKey);
  if (cached === undefined) {
    cached = new Intl.DateTimeFormat(locale, options);
    formatters.set(cacheKey, cached);
  }
  return cached;
}
const clockTime = (locale: string, at: Date) =>
  formatter(locale, "time", { hour: "numeric", minute: "2-digit" }).format(at);

const DAY_MS = 24 * 60 * 60 * 1_000;
const dayNumber = (date: Date) =>
  Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS;

function ChatTime(props: { readonly createdAt: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const locale = useFormattingLocale();
  const at = new Date(props.createdAt);
  // Read on the minute, so a time says Today until midnight and Yesterday after.
  const days = dayNumber(new Date(useNowMinuteMs())) - dayNumber(at);
  const time = clockTime(locale, at);
  const label =
    days <= 0
      ? m(msg({ context: "a chat's time, today" })`Today ${{ time }}`)
      : days === 1
        ? m(msg`Yesterday ${{ time }}`)
        : days < 7
          ? `${formatter(locale, "weekday", { weekday: "long" }).format(at)} ${time}`
          : `${formatter(locale, "date", { month: "short", day: "numeric" }).format(at)} ${time}`;
  return (
    <View layout={{ alignItems: "center", paddingTop: 12, paddingBottom: 12 }}>
      <Text fontSize={size("caption")} fontWeight="medium" color={theme.muted}>
        {label}
      </Text>
    </View>
  );
}

function ChatSeen(props: { readonly rowId: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  return (
    // Pulled up into the gap under the bubble, the way a time sits under a message.
    <EnterView
      motion={always(SEEN_ENTERS)}
      motionKey={props.rowId}
      layout={{
        marginTop: -rem(0.5),
        paddingBottom: rem(0.75),
        paddingRight: GUTTER + 4,
        alignItems: "flex-end",
      }}
    >
      <Text fontSize={size("caption")} fontWeight="medium" color={theme.muted}>
        {m(msg({ context: "the bot has read the user's message" })`Seen`)}
      </Text>
    </EnterView>
  );
}

function useActivityLabel(environmentId: EnvironmentId, activity: BotChatActivity): string {
  const m = useMessages();
  // A session it waits on goes by its title, which the client knows.
  const waitedOn = useOptionalAtomValue(
    activity.kind === "waiting" && activity.name === null && activity.threadId !== null
      ? environmentThreadShells.quietThreadShellAtom({
          environmentId,
          threadId: ThreadId.make(activity.threadId),
        })
      : null,
  );
  switch (activity.kind) {
    case "exploring":
      return m(msg({ context: "what a bot is doing" })`Exploring`);
    case "building":
      return m(msg({ context: "what a bot is doing" })`Building`);
    case "running":
      return m(msg({ context: "what a bot is doing" })`Running`);
    case "browsing":
      return m(msg({ context: "what a bot is doing" })`Browsing`);
    case "thinking":
      return m(msg({ context: "what a bot is doing" })`Thinking`);
    case "waiting": {
      const name = activity.name ?? waitedOn?.title.trim();
      return name
        ? m(msg({ context: "what a bot is doing" })`Waiting on ${{ name }}`)
        : m(msg({ context: "what a bot is doing" })`Waiting`);
    }
  }
}

const PILL_LAYOUT = {
  minHeight: 40,
  flexDirection: "row",
  alignItems: "center",
  alignSelf: "flex-start",
  gap: 6,
  paddingLeft: 6,
  paddingRight: 12,
  borderWidth: 1,
} as const;
const PILL_ROW_LAYOUT = {
  ...REPLY_ROW_LAYOUT,
  paddingBottom: rem(0.75),
  alignItems: "flex-start",
  gap: 8,
} as const;

/**
 * One line while the bot works: its pet in motion and a word for what it does. It alone reads the
 * live thread, so streamed text re-renders this row and not the list; it is empty while the reply
 * streams into its bubble.
 */
function ChatStatus(props: { readonly runId: RunId; readonly entry: EnvironmentBot }) {
  const { threadRef } = useTimelineActions();
  const items = useAtomValue(environmentThreadDetails.visibleTurnItemsAtom(threadRef));
  const activity = botChatActivity(items, props.runId);
  return activity === null ? null : (
    <ChatStatusPill runId={props.runId} entry={props.entry} activity={activity} />
  );
}

function ChatStatusPill(props: {
  readonly runId: RunId;
  readonly entry: EnvironmentBot;
  readonly activity: BotChatActivity;
}) {
  const { entry, activity } = props;
  const theme = useTheme();
  const size = useTextRoles();
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const label = useActivityLabel(entry.environmentId, activity);
  const active = useBotScreenActive();
  const reaction = useAtomValue(
    environmentBots.botReactionAtom(environmentBotKey(entry.environmentId, entry.bot.id)),
  );
  const state =
    reaction ??
    (activity.kind === "exploring" || activity.kind === "browsing"
      ? "searching"
      : activity.kind === "thinking" || activity.kind === "waiting"
        ? "thinking"
        : "working");
  return (
    <EnterView motion={always(PILL_ENTERS)} motionKey={props.runId} layout={PILL_ROW_LAYOUT}>
      <View layout={PILL_LAYOUT} style={{ borderColor: theme.border, cornerRadius: 20 }}>
        <BotPetAvatar
          pet={pet}
          state={state}
          size={26}
          motion={active ? "auto" : "still"}
          loop={reaction !== null}
        />
        <EnterView motion={always({ duration: 0.16 })} motionKey={label}>
          <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={1}>
            {label}
          </Text>
        </EnterView>
      </View>
    </EnterView>
  );
}

/**
 * Where the status pill was when the run failed: the pet, that it could not answer and why when the
 * thread says, and the user's message sent again in one tap.
 */
function ChatFailed(props: {
  readonly rowId: string;
  readonly chat: BotChat;
  readonly retryText: string | null;
}) {
  const { chat, retryText } = props;
  const { threadRef } = useTimelineActions();
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const pet = useBotPet(chat.entry.environmentId, chat.entry.bot.pet);
  const runtime = useAtomValue(environmentThreadShells.quietThreadShellAtom(threadRef))?.runtime;
  const limited = runtime?.lastErrorClass === "usage_limit";
  const resetAt = limited ? (runtime.usageLimitResetAt ?? null) : null;
  const resetPassed = useDeadlinePassed(resetAt === null ? null : Date.parse(resetAt));
  const [retrying, setRetrying] = useState(false);
  // Worded as the thread's timeline words the limit.
  const reason = !limited
    ? null
    : resetAt === null
      ? m(msg("Usage limit reached."))
      : m(
          msg`Usage limit reached. Retry after ${{
            resetTime: `${shortDateTimeFormat().format(new Date(resetAt))} (${shortDateTimeFormat().resolvedOptions().timeZone})`,
          }}.`,
        );
  // A limit that has not reset would fail the same way.
  const onRetry = limited && !resetPassed ? undefined : chat.onRetry;
  return (
    <EnterView motion={always(PILL_ENTERS)} motionKey={props.rowId} layout={PILL_ROW_LAYOUT}>
      <View layout={PILL_LAYOUT} style={{ borderColor: theme.border, cornerRadius: 20 }}>
        <BotPetAvatar pet={pet} state="oops" size={26} />
        <Text
          fontSize={size("footnote")}
          color={theme.secondary}
          numberOfLines={0}
          layout={{ flexShrink: 1 }}
        >
          {m(msg`${{ name: chat.entry.bot.name }} could not answer`)}
        </Text>
      </View>
      {reason === null ? null : (
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={0}
          layout={{ paddingLeft: 4, paddingRight: 4 }}
        >
          {reason}
        </Text>
      )}
      {onRetry === undefined || retryText === null ? null : (
        <Button
          label={m(msg("Try again"))}
          icon="arrow.clockwise"
          compact
          loading={retrying}
          onPress={() => {
            setRetrying(true);
            void onRetry(retryText).finally(() => setRetrying(false));
          }}
        />
      )}
    </EnterView>
  );
}

// A stored wall time names no date or zone, so it is formatted in UTC where nothing shifts it.
function useRoutineLabel(routine: NonNullable<BotOkCard["routine"]>): string {
  const m = useMessages();
  const locale = useFormattingLocale();
  const [hours, minutes] = routine.timeOfDay.split(":").map(Number);
  const time = formatter(locale, "time-utc", {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  }).format(new Date(Date.UTC(2000, 0, 1, hours ?? 9, minutes ?? 0)));
  const weekdays = [...new Set(routine.weekdays ?? [])].sort((a, b) => a - b);
  if (weekdays.length === 0 || weekdays.length === 7) return m(msg`Every day at ${{ time }}`);
  const weekday = formatter(locale, "weekday-short-utc", { weekday: "short", timeZone: "UTC" });
  // 2024-01-07 was a Sunday.
  const days = weekdays.map((day) => weekday.format(new Date(Date.UTC(2024, 0, 7 + day))));
  return m(msg`${{ days: days.join(", ") }} at ${{ time }}`);
}

function RoutineLine(props: { readonly routine: NonNullable<BotOkCard["routine"]> }) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={0}>
      {useRoutineLabel(props.routine)}
    </Text>
  );
}

/** An action the bot prepared: one tap to do it or not, then how the user answered. */
function OkCard(props: { readonly card: BotOkCard; readonly environmentId: EnvironmentId }) {
  const { card, environmentId } = props;
  const { threadRef } = useTimelineActions();
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const locale = useFormattingLocale();
  const openLink = useThreadLinkPress(threadRef);
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
  // The answer on its way, so its button spins and the other waits.
  const [answering, setAnswering] = useState<"approve" | "decline" | null>(null);
  const answer = async (approve: boolean) => {
    impactHaptic();
    setAnswering(approve ? "approve" : "decline");
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.answerBotOk, {
      environmentId,
      input: { botId: card.botId, cardId: card.id, approve },
    });
    setAnswering(null);
    alertBotFailure(approve ? m(msg("Could not do it")) : m(msg("Could not answer")), result, m);
  };
  const time = card.answeredAt === null ? "" : clockTime(locale, new Date(card.answeredAt));
  const outcome =
    card.status === "approved"
      ? card.routine === undefined
        ? m(msg`You approved · ${{ time }}`)
        : m(msg`Routine made · ${{ time }}`)
      : card.status === "declined"
        ? m(msg`You said not now · ${{ time }}`)
        : null;
  const { link } = card;
  return (
    <View layout={{ ...REPLY_ROW_LAYOUT, paddingBottom: rem(1.25), alignItems: "flex-start" }}>
      <View
        layout={{ maxWidth: "85%", gap: 4, padding: 16, borderWidth: 1 }}
        style={{ background: theme.card, borderColor: theme.border, cornerRadius: BUBBLE_RADIUS }}
      >
        <Text
          fontSize={size("body")}
          fontWeight="semibold"
          color={theme.foreground}
          numberOfLines={0}
        >
          {card.title}
        </Text>
        {card.routine === undefined ? null : <RoutineLine routine={card.routine} />}
        {card.detail === undefined ? null : (
          <Text fontSize={size("footnote")} color={theme.foreground} numberOfLines={0}>
            {card.detail}
          </Text>
        )}
        {link === undefined ? null : (
          <Pressable
            onPress={() => openLink(link)}
            layout={{ alignSelf: "flex-start", paddingTop: 6, paddingBottom: 6 }}
          >
            <Text fontSize={size("footnote")} color={theme.primaryText}>
              {m(msg({ context: "verb, opens a link" })`Open`)}
            </Text>
          </Pressable>
        )}
        {outcome !== null || !canAnswer ? (
          <Text
            fontSize={size("caption")}
            color={theme.secondary}
            numberOfLines={0}
            layout={{ marginTop: 4 }}
          >
            {outcome ?? m(msg("Waiting for an OK"))}
          </Text>
        ) : (
          <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 8, marginTop: 10 }}>
            <Button
              label={m(msg("Do it"))}
              tone="primary"
              compact
              loading={answering === "approve"}
              disabled={answering === "decline"}
              onPress={() => void answer(true)}
            />
            <Button
              label={m(msg("Not now"))}
              compact
              loading={answering === "decline"}
              disabled={answering === "approve"}
              onPress={() => void answer(false)}
            />
          </View>
        )}
      </View>
    </View>
  );
}
