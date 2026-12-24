import { useAtomValue } from "@effect/atom-react";
import type { BotMessageReactionTarget } from "@t3tools/client-runtime/state/bot-message-reactions";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  resolveUserMessageFileCards,
  resolveUserMessagePresentation,
  splitUserMessageFileQuotes,
  withoutVoiceReferences,
} from "@t3tools/client-runtime/user-message";
import type { ThreadFeedEntry } from "@t3tools/client-runtime/work-log/thread-feed";
import { type EnvironmentId, MessageId } from "@t3tools/contracts/baseSchemas";
import { BOT_MEMORY_NOTE_MAX_LENGTH, type BotOkCard, botMessageBody } from "@t3tools/contracts/bot";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import {
  assistantCitationsToPlainText,
  collectAssistantCitations,
} from "@t3tools/shared/assistantCitations";
import { botReplyExcerpt } from "@t3tools/shared/botNotifications";
import {
  leadingReply,
  replaceComposerContextReferences,
} from "@t3tools/shared/composerContextReferences";
import { voiceMessageDuration } from "@t3tools/shared/speech";
import { msg } from "gt-i18n";
import { memo, type ReactNode, useContext, useLayoutEffect, useRef, useState } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { AnimationCurve, type Corner, Image, Text, View, type ViewRef } from "nitro-ui-renderer";
import type { View as NativeView } from "nitro-ui-renderer/hybrids";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { copyText } from "../../platform/native.ts";
import type { DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, useBotForThread } from "../../state/bots.ts";
import { discardAttachmentFiles } from "../../state/attachmentCache.ts";
import { useOptionalAtomValue } from "../../state/optionalAtom.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import {
  type OutgoingMessage,
  retryQueuedMessage,
  takeQueuedMessage,
} from "../../state/threadOutbox.ts";
import { environmentThreadDetails, environmentThreadShells } from "../../state/threads.ts";
import { ContextMenu, type MenuEntry } from "../../ui/ContextMenu.tsx";
import { type EnterMotion, EnterView } from "../../ui/enterMotion.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { impactHaptic, shareText } from "../../ui/uikit.ts";
import { localImageLoader } from "../thread/AttachmentStrip.tsx";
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
  UserMessageBubbleContent,
  useTimelineActions,
} from "../thread/Timeline.tsx";
import { appendToComposer, returnToComposer } from "../thread/Composer.tsx";
import { inlineReferencedAttachmentIds, userMessageMarkdown } from "../thread/userMessageText.ts";
import { displaySize } from "../thread/ViewedImages.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import {
  always,
  BotChatContext,
  BUBBLE_RADIUS,
  GUTTER,
  REPLY_ROW_LAYOUT,
  useBotChat,
} from "./botChatContext.ts";
import { type BotChatExtraRow, isOutgoingPicture } from "./botChatFeed.ts";
import {
  BotChatExtraNotice,
  BotReplyFailedRow,
  BotSendButtons,
  BotWorkingRow,
} from "./BotChatNotices.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotNoteBubble } from "./BotNoteBubble.tsx";
import { OkCard } from "./BotOkCard.tsx";
import { useBotScreenActive, useMachineLabel } from "./botPresence.ts";
import {
  menuReaction,
  pickBotReaction,
  reactionAuthor,
  reactionMenuEntries,
  useBotReactions,
} from "./botReactions.ts";
import { useOpenBotPage } from "./botRoutes.ts";
import { showUndoToast } from "./botUndoToast.ts";
import { BotSessionPills } from "./BotSessionPills.tsx";
import { clockTime, dateFormatter, daysBetween, exactTime } from "./chatTime.ts";
import { messageReplyRecord } from "./messageReply.ts";
import { takeFlash, takeRowEntrance, takeSendFlight } from "./sendFlight.ts";
import { SwipeToReply } from "./SwipeToReply.tsx";

/** A message of the chat, with what its place among the others changes. */
export interface BotMessageRow {
  readonly entry: Extract<ThreadFeedEntry, { type: "message" | "sent-message" }>;
  readonly groupedWithPrevious: boolean;
  readonly groupedWithNext: boolean;
  /** An agent's message, folded to one line until opened. */
  readonly expanded: boolean;
  /** The flash a quote's jump gave this message, or 0. */
  readonly flash: number;
  /** The user's own message until the thread lists it. */
  readonly outgoing?: OutgoingMessage | undefined;
}

const GROUPED_CORNER_RADIUS = 6;
const REPLY_BUBBLE_SHARE = 0.92;
const USER_BUBBLE_SHARE = 0.8;
const BUBBLE_PADDING = { paddingLeft: 14, paddingRight: 14, paddingTop: 10, paddingBottom: 10 };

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

const BADGE_HEIGHT = 24;
const BADGE_REACH = (MIN_TOUCH_TARGET - BADGE_HEIGHT) / 2;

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
        alignItems: "center",
        justifyContent: "center",
        minWidth: MIN_TOUCH_TARGET,
        height: MIN_TOUCH_TARGET,
        // The badge sits over the bubble's edge; what a finger needs around it takes no room.
        marginTop: -10 - BADGE_REACH,
        marginBottom: -BADGE_REACH,
      }}
    >
      <View
        layout={{
          flexDirection: "row",
          alignItems: "center",
          gap: 2,
          height: BADGE_HEIGHT,
          marginLeft: 12,
          marginRight: 12,
          paddingLeft: 6,
          paddingRight: 6,
          borderWidth: 2,
        }}
        style={{
          background: theme.botBubble,
          borderColor: theme.screen,
          cornerRadius: BADGE_HEIGHT / 2,
        }}
      >
        {pills.map((pill) => (
          <Text key={pill.emoji} fontSize={13}>
            {pill.emoji}
          </Text>
        ))}
      </View>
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
  readonly createdAt: string;
  readonly target: BotMessageReactionTarget | null;
  readonly onReply: (() => void) | undefined;
  readonly maxWidth: number;
  readonly padded?: boolean;
  readonly outgoing?: OutgoingMessage | undefined;
  readonly children: ReactNode;
}) {
  const { outgoing, target, text } = props;
  const theme = useTheme();
  const m = useMessages();
  const locale = useFormattingLocale();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const { threadRef } = useTimelineActions();
  const { bot, environmentId } = props.entry;
  const canRemember = useAtomValue(serverEnvironment.addBotMemory.permissionAtom(environmentId));
  const user = props.tone === "user";
  const background = user ? theme.botChatUserBubble : theme.botBubble;
  // The user reacts to the bot's messages; the bot reacts to the user's.
  const reactable = !user && target !== null ? target : null;
  const outgoingItems = (message: OutgoingMessage): ReadonlyArray<MenuEntry> => [
    ...(text === "" ? [] : [{ id: "copy", title: m(msg("Copy")), systemImage: "doc.on.doc" }]),
    ...(message.state === "sending"
      ? []
      : [
          {
            id: "edit-outgoing",
            title: m(msg({ context: "verb, button" })`Edit`),
            systemImage: "pencil",
          },
          {
            id: "delete-outgoing",
            title: m(msg({ context: "verb, button" })`Delete`),
            systemImage: "trash",
            destructive: true,
          },
        ]),
  ];
  const messageItems = (): ReadonlyArray<MenuEntry> => [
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
          ...(canRemember
            ? [{ id: "remember", title: m(msg("Remember this")), systemImage: "brain" }]
            : []),
        ]),
    ...(props.onReply === undefined
      ? []
      : [{ id: "routine", title: m(msg("Make it a routine")), systemImage: "calendar" }]),
  ];
  const remember = async () => {
    const note = botReplyExcerpt(text, BOT_MEMORY_NOTE_MAX_LENGTH);
    if (note === null) return;
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.addBotMemory, {
      environmentId,
      input: { botId: bot.id, text: note },
    });
    alertBotFailure(m(msg("Could not save it")), result, m);
    if (result._tag !== "Success") return;
    const { id: noteId } = result.value.note;
    showUndoToast(m(msg`${{ name: bot.name }} will remember this`), m(msg("Undo")), () => {
      void runAtomCommand(appAtomRegistry, serverEnvironment.deleteBotMemory, {
        environmentId,
        input: { botId: bot.id, noteId },
      }).then((undone) => alertBotFailure(m(msg("Could not undo")), undone, m));
    });
  };
  const onSelect = (id: string) => {
    const reaction = reactable === null ? null : menuReaction(id);
    if (reactable !== null && reaction !== null) {
      if (reaction === "more") {
        navigation.push("BotReactions", { ...threadRef, messageId: reactable.messageId });
      } else void pickBotReaction(props.entry, reactable, reaction.emoji, m);
    } else if (outgoing !== undefined && id === "edit-outgoing") {
      void takeQueuedMessage(outgoing.messageId).then((message) => {
        if (message !== null) returnToComposer(threadRef, message);
      });
    } else if (outgoing !== undefined && id === "delete-outgoing") {
      void takeQueuedMessage(outgoing.messageId).then((message) => {
        if (message !== null) discardAttachmentFiles(message.attachments);
      });
    } else if (id === "reply") props.onReply?.();
    else if (id === "copy") copyText(text);
    else if (id === "select") navigation.push("BotMessageText", { ...threadRef, text });
    else if (id === "share") shareText(botReplyExcerpt(text, Number.POSITIVE_INFINITY) ?? text);
    else if (id === "remember") void remember();
    else if (id === "routine") {
      props.onReply?.();
      appendToComposer(threadRef, m(msg("Do this every day at 9:00.")));
    }
  };
  return (
    <ContextMenu
      title={exactTime(locale, new Date(props.createdAt))}
      items={() => (outgoing === undefined ? messageItems() : outgoingItems(outgoing))}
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
            createdAt={entry.createdAt}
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

/** Why a message is not with the bot yet, and what the user can do about it. */
function OutgoingState(props: { readonly message: OutgoingMessage }) {
  const { message } = props;
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const machine = useMachineLabel(message.environmentId);
  if (message.state === "sending") return null;
  if (message.state === "waiting") {
    return (
      <View layout={{ flexDirection: "row", alignItems: "center", gap: 5, maxWidth: "100%" }}>
        <Icon name="clock" size={12} color={theme.muted} />
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={0}
          layout={{ flexShrink: 1 }}
        >
          {machine === null
            ? m(msg("Sends when your machine is back"))
            : m(msg`Sends when ${{ machine }} is back`)}
        </Text>
      </View>
    );
  }
  return (
    <Pressable
      onPress={() => void retryQueuedMessage(message.messageId)}
      layout={{
        minHeight: MIN_TOUCH_TARGET,
        maxWidth: "100%",
        alignItems: "flex-end",
        justifyContent: "center",
        gap: 2,
      }}
    >
      <Text
        fontSize={size("footnote")}
        fontWeight="medium"
        color={theme.danger}
        textAlign="end"
        numberOfLines={0}
      >
        {m(msg("Not sent · Try again"))}
      </Text>
      {message.failure ? (
        <Text fontSize={size("caption")} color={theme.secondary} textAlign="end" numberOfLines={0}>
          {message.failure}
        </Text>
      ) : null}
    </Pressable>
  );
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
        {row.outgoing?.attachments.filter(isOutgoingPicture).map((picture) => (
          <MessageBubble
            key={picture.id}
            entry={bot}
            tone="user"
            row={row}
            text={shown}
            createdAt={row.entry.createdAt}
            target={null}
            onReply={undefined}
            maxWidth={maxWidth}
            padded={false}
            outgoing={row.outgoing}
          >
            <Image
              image={localImageLoader(picture.path)}
              resizeMode="cover"
              layout={{ ...displaySize(maxWidth, picture), overflow: "hidden" }}
              style={{ cornerRadius: BUBBLE_RADIUS, opacity: 0.6 }}
            />
          </MessageBubble>
        ))}
        {hasBubble ? (
          <View ref={setView} style={{ opacity: row.outgoing === undefined ? 1 : 0.6 }}>
            <EnterView motion={enters} motionKey={row.entry.id}>
              <MessageBubble
                entry={bot}
                tone="user"
                row={row}
                text={shown}
                createdAt={row.entry.createdAt}
                target={null}
                onReply={reply}
                maxWidth={maxWidth}
                padded={!voiceOnly}
                outgoing={row.outgoing}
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
        {row.outgoing === undefined ? (
          <ReactionBadge entry={bot} target={{ ...threadRef, messageId: message.id }} side="end" />
        ) : (
          <OutgoingState message={row.outgoing} />
        )}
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
        minHeight: MIN_TOUCH_TARGET,
        maxWidth: props.maxWidth,
        justifyContent: "center",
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
            minHeight: MIN_TOUCH_TARGET,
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
export const BotChatExtra = memo(function BotChatExtra(props: {
  readonly row: BotChatExtraRow;
  /** The flash a jump gave this row, or 0. */
  readonly flash: number;
}) {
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
      return <BotWorkingRow runId={row.runId} startedAt={row.startedAt} />;
    case "bot-failed":
      return <BotReplyFailedRow rowId={row.id} runId={row.runId} retry={row.retry} />;
    case "bot-extra":
      return <BotChatExtraNotice extra={row.extra} />;
    case "bot-choices":
      return (
        <View layout={{ ...REPLY_ROW_LAYOUT, paddingBottom: rem(0.75) }}>
          <BotSendButtons id={row.id} texts={row.choices} />
        </View>
      );
    case "bot-sessions":
      return <ChatSessions entry={chat.entry} refs={row.refs} />;
    case "bot-ok":
      return (
        <OkCardRow
          card={row.card}
          environmentId={threadRef.environmentId}
          threadRef={threadRef}
          flash={props.flash}
        />
      );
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

function ChatTime(props: { readonly createdAt: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const locale = useFormattingLocale();
  const at = new Date(props.createdAt);
  // Read on the minute, so a time says Today until midnight and Yesterday after.
  const days = daysBetween(at, new Date(useNowMinuteMs()));
  const time = clockTime(locale, at);
  const label =
    days <= 0
      ? m(msg({ context: "a chat's time, today" })`Today ${{ time }}`)
      : days === 1
        ? m(msg`Yesterday ${{ time }}`)
        : days < 7
          ? `${dateFormatter(locale, "weekday", { weekday: "long" }).format(at)} ${time}`
          : `${dateFormatter(locale, "date", { month: "short", day: "numeric" }).format(at)} ${time}`;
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
    <EnterView
      motion={always(SEEN_ENTERS)}
      motionKey={props.rowId}
      layout={{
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

/** A card in the chat. While it waits it says where it is, for the button over the composer. */
function OkCardRow(props: {
  readonly card: BotOkCard;
  readonly environmentId: EnvironmentId;
  readonly threadRef: ScopedThreadRef;
  readonly flash: number;
}) {
  const { card, flash } = props;
  const { waitingCards } = useBotChat();
  const [view, setView] = useState<ViewRef | null>(null);
  const waits = card.status === "pending";
  useLayoutEffect(
    () => (view === null || !waits ? undefined : waitingCards.mount(card.id, view)),
    [card.id, view, waitingCards, waits],
  );
  return (
    <View layout={{ ...REPLY_ROW_LAYOUT, paddingBottom: rem(1.25), alignItems: "flex-start" }}>
      <View ref={setView} layout={{ maxWidth: "100%", alignItems: "flex-start" }}>
        <MessageFlash flash={flash} />
        <OkCard card={card} environmentId={props.environmentId} threadRef={props.threadRef} />
      </View>
    </View>
  );
}
