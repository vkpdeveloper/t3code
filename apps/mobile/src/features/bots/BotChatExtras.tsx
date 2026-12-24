import { useAtomValue } from "@effect/atom-react";
import {
  type BotChatExtra,
  botReplyChoicesShown,
  type BotStarter,
  botStarters,
} from "@t3tools/client-runtime/bot-chat";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import {
  formatWorkingDurationLabel,
  type ThreadStructureVisibleTurnItem,
} from "@t3tools/client-runtime/state/models";
import { CommandId, type ThreadId } from "@t3tools/contracts/baseSchemas";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Platform, Pressable, View } from "react-native";
import Animated from "react-native-reanimated";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import * as Dialog from "../../components/ui/Dialog";
import { iosPressedClassName, useAndroidRipple } from "../../components/ui/useAndroidRipple";
import { cn } from "../../lib/cn";
import { uuidv4 } from "../../lib/uuid";
import { useBot } from "../../state/bots";
import { botStatuses, useBotCare } from "../../state/botStatus";
import { useQuietThreadShell } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { modifyThreadOutboxMessage } from "../../state/thread-outbox";
import type { QueuedThreadMessage } from "../../state/thread-outbox-model";
import { useQuietVisibleTurnItemsValue } from "../../state/use-thread-detail";
import {
  BOT_PILL_ENTERING,
  type BotChatExtrasInput,
  type BotChatOptions,
  LEFT_CENTER_ORIGIN,
} from "./botChat";
import { BotOwnRunFailedRow } from "./BotChatFailures";
import { useEnvironmentLabel } from "./botPresence";
import { useDrillIntoBotThread } from "./botRoutes";
import { useBotTimeLabel } from "./botTime";

const NO_SESSIONS_ATOM = Atom.make<BotChatExtrasInput["sessions"]>([]);
const NO_CHOICES: ReadonlyArray<string> = [];
const NO_RUNS: BotChatExtrasInput["recentRuns"] = [];

const selectStops = (rows: ReadonlyArray<ThreadStructureVisibleTurnItem>) =>
  rows.flatMap(({ item }) => (item.type === "run_interrupt_request" ? [{ item }] : []));

/** What `botChatExtras` reads beside the messages; null outside a bot's chat. */
export function useBotChatExtrasInput(
  chat: BotChatOptions | undefined,
  threadId: ThreadId,
  /** The first loaded message while older ones can still load. */
  loadedSince: string | null,
): BotChatExtrasInput | null {
  const key = chat === undefined ? null : environmentBotKey(chat.environmentId, chat.botId);
  const ref = chat === undefined ? null : { environmentId: chat.environmentId, threadId };
  const recentRuns = useBot(key)?.bot.recentRuns ?? NO_RUNS;
  const sessions = useAtomValue(
    key === null ? NO_SESSIONS_ATOM : botStatuses.sessionStatesAtom(key),
  );
  const turnItems = useQuietVisibleTurnItemsValue(ref, selectStops);
  const createdAt = useQuietThreadShell(ref)?.createdAt ?? null;
  const canRetryRuns = useCanRetryRuns(chat);
  if (chat === undefined) return null;
  return {
    recentRuns,
    sessions,
    turnItems,
    since: loadedSince ?? createdAt,
    opened: chat.opened,
    canRetryRuns,
  };
}

/** The visit before this one, held while the chat stays open; null for one never seen. */
export function useBotChatOpened(
  threadKey: string,
  lastVisitedAt: string | null | undefined,
): BotChatOptions["opened"] {
  const read = () => ({
    threadKey,
    visit: lastVisitedAt == null ? null : { lastVisitedAt, at: new Date().toISOString() },
  });
  const [opened, setOpened] = useState(read);
  if (opened.threadKey !== threadKey) setOpened(read);
  return opened.visit;
}

/** Under a message that waits for the bot's machine; one on its way only looks faded. */
export function BotWaitingLabel(props: { readonly chat: BotChatOptions }) {
  const gt = useGT();
  const { environmentId, botId } = props.chat;
  const status = useAtomValue(botStatuses.statusAtom(environmentBotKey(environmentId, botId)));
  const machine = useEnvironmentLabel(environmentId);
  if (status.kind !== "offline") return null;
  return (
    <View className="mt-1 flex-row items-center gap-1 pr-0.5">
      <SymbolView name="clock" size={12} tintColorClassName="accent-icon-muted" />
      <Text className="shrink text-xs text-foreground-muted">
        {machine === null
          ? gt`Sends when your machine is back`
          : gt`Sends when ${{ machine }} is back`}
      </Text>
    </View>
  );
}

/** Under a message the server refused: why, and a tap to send it again. */
export function BotRefusedMessage(props: { readonly message: QueuedThreadMessage }) {
  const gt = useGT();
  const { failure, messageId } = props.message;
  // The server answers a refused command id from its receipt, so this needs a new one.
  const retry = () => {
    modifyThreadOutboxMessage(messageId, ({ failure: _failure, ...message }) => ({
      ...message,
      commandId: CommandId.make(uuidv4()),
    })).catch(() => Dialog.alert(gt`Couldn't send`));
  };
  return (
    <Pressable
      accessibilityRole="button"
      onPress={retry}
      className="min-h-11 items-end justify-center gap-0.5 pr-0.5 active:opacity-70"
    >
      <Text className="text-right font-t3-medium text-sm text-danger-foreground">
        {gt`Not sent · Try again`}
      </Text>
      {failure ? (
        <Text className="text-right text-xs text-foreground-secondary">{failure}</Text>
      ) : null}
    </Pressable>
  );
}

const NO_PERMISSION_ATOM = Atom.make(false);

function useCanRetryRuns(chat: BotChatOptions | undefined): boolean {
  const permitted = useAtomValue(
    chat === undefined
      ? NO_PERMISSION_ATOM
      : serverEnvironment.retryBotRun.permissionAtom(chat.environmentId),
  );
  return useBotCare(chat?.environmentId ?? null) && permitted;
}

/** Something that happened beside the chat's messages. */
export function BotChatExtraRow(props: {
  readonly chat: BotChatOptions;
  readonly threadId: ThreadId;
  readonly extra: BotChatExtra;
}) {
  const { chat, extra, threadId } = props;
  switch (extra.kind) {
    case "run-failed":
      return <BotOwnRunFailedRow chat={chat} threadId={threadId} extra={extra} />;
    case "session-ended":
      return <SessionEndedRow extra={extra} />;
    case "stopped-by-you":
      return <StoppedRow at={extra.createdAt} />;
    case "new":
      return <NewDivider />;
  }
}

function StoppedRow(props: { readonly at: string }) {
  const gt = useGT();
  const time = useBotTimeLabel()(props.at);
  return (
    <Text className="mb-3 text-center text-xs font-t3-medium tabular-nums text-foreground-muted">
      {gt`You stopped this · ${{ time }}`}
    </Text>
  );
}

function NewDivider() {
  const gt = useGT();
  return (
    <View className="mb-3 mt-1 flex-row items-center gap-3 px-1">
      <View className="h-px flex-1 bg-primary/40" />
      <Text className="text-xs font-t3-medium text-primary-text">
        {gt({ context: "divider above the messages you have not read" })`New`}
      </Text>
      <View className="h-px flex-1 bg-primary/40" />
    </View>
  );
}

/** How a session the bot started or watches ended, and the way into it. */
function SessionEndedRow(props: {
  readonly extra: Extract<BotChatExtra, { readonly kind: "session-ended" }>;
}) {
  const { extra } = props;
  const gt = useGT();
  const m = useMessages();
  const ripple = useAndroidRipple();
  const openThread = useDrillIntoBotThread();
  const { title } = extra;
  const duration =
    extra.tookMs !== null && extra.tookMs >= 60_000
      ? formatWorkingDurationLabel(extra.tookMs, m)
      : null;
  const label =
    extra.outcome === "failed"
      ? gt({ context: "a session a bot started" })`${{ title }} · failed`
      : duration === null
        ? gt({ context: "a session a bot started" })`${{ title }} · done`
        : gt({ context: "a session a bot started" })`${{ title }} · done in ${{ duration }}`;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityHint={gt`Opens the session`}
      onPress={() => openThread(extra.ref)}
      android_ripple={ripple}
      unstable_pressDelay={Platform.OS === "android" ? 50 : undefined}
      className={cn(
        "mb-3 min-h-11 max-w-full flex-row items-center gap-2 self-start rounded-[22px] border border-border px-3.5 py-2 android:overflow-hidden",
        iosPressedClassName,
      )}
    >
      <View
        className={cn(
          "size-2 rounded-full",
          extra.outcome === "failed" ? "bg-destructive" : "bg-success",
        )}
      />
      <Text className="min-w-0 shrink text-sm tabular-nums text-foreground" numberOfLines={2}>
        {label}
      </Text>
      <Text className="text-sm font-t3-medium text-primary-text">
        {gt({ context: "verb, button" })`Open`}
      </Text>
    </Pressable>
  );
}

function ChoiceButton(props: {
  readonly label: string;
  readonly disabled: boolean;
  readonly onPress: () => void;
}) {
  const ripple = useAndroidRipple();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityState={{ disabled: props.disabled }}
      disabled={props.disabled}
      onPress={props.onPress}
      android_ripple={ripple}
      className={cn(
        "min-h-11 max-w-full items-center justify-center rounded-[22px] border border-primary/50 bg-screen px-4 py-2 android:overflow-hidden",
        props.disabled ? "opacity-45" : iosPressedClassName,
      )}
    >
      <Text className="text-center text-base text-primary-text">{props.label}</Text>
    </Pressable>
  );
}

/** Sends one line at a time: a second tap waits for the first. */
function useSendOnce(chat: BotChatOptions) {
  const [sending, setSending] = useState(false);
  const { onSend } = chat;
  const send = async (text: string) => {
    if (onSend === undefined || sending) return;
    setSending(true);
    await onSend({ text, attachments: [] });
    setSending(false);
  };
  return { sending, send };
}

/** The answers to offer now; none outside a bot's chat. */
export function useBotReplyChoices(
  chat: BotChatOptions | undefined,
  latestRun: Parameters<typeof botReplyChoicesShown>[0]["latestRun"],
): ReadonlyArray<string> {
  const entry = useBot(
    chat === undefined ? null : environmentBotKey(chat.environmentId, chat.botId),
  );
  return entry === null
    ? NO_CHOICES
    : botReplyChoicesShown({
        bot: entry.bot,
        latestRun,
        canSend: chat?.onSend !== undefined,
      });
}

/** Answers the bot offers to its latest message; a tap sends one as the user's own words. */
export function BotReplyChoices(props: {
  readonly chat: BotChatOptions;
  readonly choices: ReadonlyArray<string>;
}) {
  const { sending, send } = useSendOnce(props.chat);
  return (
    <Animated.View
      entering={BOT_PILL_ENTERING}
      style={LEFT_CENTER_ORIGIN}
      className="mb-3 flex-row flex-wrap gap-2 px-1"
    >
      {props.choices.map((choice) => (
        <ChoiceButton
          key={choice}
          label={choice}
          disabled={sending}
          onPress={() => void send(choice)}
        />
      ))}
    </Animated.View>
  );
}

/** First things to ask in an empty chat. */
export function BotChatStarters(props: { readonly chat: BotChatOptions }) {
  const { chat } = props;
  const gt = useGT();
  const { sending, send } = useSendOnce(chat);
  const bot = useBot(environmentBotKey(chat.environmentId, chat.botId))?.bot;
  if (bot === undefined || chat.onSend === undefined) return null;
  const words = (starter: BotStarter) => {
    switch (starter.kind) {
      case "job":
        return starter.example;
      case "abilities":
        return gt`What can you do?`;
      case "every-morning":
        return gt`Do this every morning`;
    }
  };
  return (
    <View className="mt-3 items-center gap-2">
      {botStarters(bot).map((starter) => {
        const label = words(starter);
        return (
          <ChoiceButton
            key={starter.kind}
            label={label}
            disabled={sending}
            onPress={() => void send(label)}
          />
        );
      })}
    </View>
  );
}
