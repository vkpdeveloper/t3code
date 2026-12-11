import { useAtomValue } from "@effect/atom-react";
import {
  type BotChatActivity,
  botChatActivity,
  botChatTimeBreak,
} from "@t3tools/client-runtime/bots";
import {
  type ThreadFeedLatestRun,
  threadFeedRunIsUnsettled,
} from "@t3tools/client-runtime/work-log/thread-feed";
import {
  type EnvironmentId,
  isCompactionCommandMessage,
  type RunId,
  ThreadId,
} from "@t3tools/contracts";
import type { BotMessageReactionTarget } from "@t3tools/client-runtime/state/bot-message-reactions";
import { useGT } from "gt-react-native";
import { AsyncResult } from "effect/reactivity";
import type { ReactNode } from "react";
import { Pressable, View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useNowMinuteMs } from "../../lib/clock";
import { tryCopyTextWithHaptic } from "../../lib/copyTextWithHaptic";
import { scopedThreadKey } from "../../lib/scopedEntities";
import type { EnvironmentBot } from "../../state/bots";
import { useQuietThreadShell } from "../../state/entities";
import { mobilePreferencesAtom, saveMobilePreferences } from "../../state/preferences";
import { useSelectedThreadFeedTurnItems } from "../../state/use-thread-detail";
import { useAtomCommand } from "../../state/use-atom-command";
import type { ThreadFeedRow } from "../threads/pending-thread-feed";
import { BotReplyActions } from "./BotMessageReactions";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petSprites";

/** What a bot's chat needs beside its rows. */
export interface BotChatOptions {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
  /** Opens the full timeline, for the work the chat leaves out. */
  readonly onShowWork: () => void;
}

/**
 * Whether a bot's thread shows its full timeline instead of its chat, remembered per thread.
 * Off by default; the chat is the bot.
 */
export function useBotShowWork(
  entry: EnvironmentBot | null,
): readonly [boolean, (show: boolean) => void] {
  const preferences = useAtomValue(mobilePreferencesAtom);
  const savePreferences = useAtomCommand(saveMobilePreferences);
  const key = entry === null ? null : scopedThreadKey(entry.environmentId, entry.bot.threadId);
  const shown =
    key !== null &&
    AsyncResult.isSuccess(preferences) &&
    (preferences.value.botShowWorkThreads ?? []).includes(key);
  const setShown = (show: boolean) => {
    if (key === null) return;
    void savePreferences({
      transform: (current) => {
        const others = (current.botShowWorkThreads ?? []).filter((thread) => thread !== key);
        return { botShowWorkThreads: show ? [...others, key] : others };
      },
    });
  };
  return [shown, setShown];
}

function chatEntry(entry: ThreadFeedRow): boolean {
  switch (entry.type) {
    case "guest-pending":
      return true;
    case "message": {
      const { message } = entry;
      if (message.role === "user") return !isCompactionCommandMessage(message);
      // A finished reply with no words (the bot answered with a reaction or a motion) is no bubble.
      return message.streaming || message.text.trim() !== "" || message.attachments.length > 0;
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

/**
 * A bot's thread as a chat: its messages, a time where the talk paused, and one status line
 * while the bot works. Its work, the prompts that woke it and every notice stay out.
 */
export function deriveBotChatFeed(
  feed: ReadonlyArray<ThreadFeedRow>,
  latestRun: ThreadFeedLatestRun | null,
): ReadonlyArray<ThreadFeedRow> {
  const rows: ThreadFeedRow[] = [];
  let previousMs: number | null = null;
  for (const entry of feed) {
    if (!chatEntry(entry)) continue;
    const atMs = Date.parse(entry.createdAt);
    if (Number.isFinite(atMs)) {
      if (botChatTimeBreak(previousMs, atMs)) {
        rows.push({ type: "bot-time", id: `bot-time:${entry.id}`, createdAt: entry.createdAt });
      }
      previousMs = atMs;
    }
    rows.push(entry);
  }
  if (threadFeedRunIsUnsettled(latestRun)) {
    rows.push({
      type: "bot-status",
      id: "bot-status",
      createdAt: latestRun.startedAt ?? rows.at(-1)?.createdAt ?? "",
      runId: latestRun.runId,
    });
  }
  return rows;
}

// One formatter per locale; Hermes pays tens of milliseconds to build one.
const weekdayFormatters = new Map<string, Intl.DateTimeFormat>();
const dateFormatters = new Map<string, Intl.DateTimeFormat>();
const timeFormatters = new Map<string, Intl.DateTimeFormat>();
function cachedFormatter(
  cache: Map<string, Intl.DateTimeFormat>,
  locale: string,
  options: Intl.DateTimeFormatOptions,
) {
  let formatter = cache.get(locale);
  if (formatter === undefined) {
    formatter = new Intl.DateTimeFormat(locale, options);
    cache.set(locale, formatter);
  }
  return formatter;
}

export function BotChatTime(props: { readonly createdAt: string }) {
  const gt = useGT();
  const locale = useFormattingLocale();
  const at = new Date(props.createdAt);
  // Read on the minute, so a time says Today until midnight and Yesterday after.
  const today = new Date(useNowMinuteMs());
  const dayMs = 24 * 60 * 60 * 1_000;
  const startOf = (date: Date) =>
    Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / dayMs;
  const days = startOf(today) - startOf(at);
  const time = cachedFormatter(timeFormatters, locale, {
    hour: "numeric",
    minute: "2-digit",
  }).format(at);
  const label =
    days <= 0
      ? gt({ context: "a chat's time, today" })`Today ${{ time }}`
      : days === 1
        ? gt`Yesterday ${{ time }}`
        : days < 7
          ? `${cachedFormatter(weekdayFormatters, locale, { weekday: "long" }).format(at)} ${time}`
          : `${cachedFormatter(dateFormatters, locale, { month: "short", day: "numeric" }).format(at)} ${time}`;
  return (
    <Text className="pt-2 pb-3 text-center text-xs tabular-nums text-foreground-secondary">
      {label}
    </Text>
  );
}

function useActivityLabel(environmentId: EnvironmentId, activity: BotChatActivity): string {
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

/**
 * One line while the bot works: its pet in motion and a word for what it does. It alone reads the
 * live thread, so streamed text re-renders this row and not the feed; it is empty while the
 * reply streams into its bubble.
 */
export function BotChatStatus(props: { readonly runId: RunId; readonly chat: BotChatOptions }) {
  const items = useSelectedThreadFeedTurnItems(true);
  const activity = botChatActivity(items, props.runId);
  if (activity === null) return null;
  return <BotChatStatusLine chat={props.chat} activity={activity} />;
}

function BotChatStatusLine(props: {
  readonly chat: BotChatOptions;
  readonly activity: BotChatActivity;
}) {
  const gt = useGT();
  const pet = useBotPet(props.chat.environmentId, props.chat.petId);
  const label = useActivityLabel(props.chat.environmentId, props.activity);
  const state =
    props.activity.kind === "exploring" || props.activity.kind === "browsing"
      ? "searching"
      : props.activity.kind === "thinking" || props.activity.kind === "waiting"
        ? "thinking"
        : "working";
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={gt`${{ label }}. Show work`}
      onPress={props.chat.onShowWork}
      className="mb-3 flex-row items-center gap-1.5 self-start px-1 py-0.5"
    >
      <BotPetAvatar pet={pet} state={state} size={24} />
      <Text className="text-sm text-foreground-secondary">{label}</Text>
    </Pressable>
  );
}

/**
 * A reply from the bot as a bubble on the left. A long press on a reply with `target` opens its
 * reactions and Copy; without one it copies. `reactions` is where a message's reactions mount,
 * under the bubble.
 */
export function BotReplyBubble(props: {
  readonly text: string;
  readonly groupedWithNext: boolean;
  readonly children: ReactNode;
  readonly reactions?: ReactNode;
  readonly target?: BotMessageReactionTarget;
}) {
  const gt = useGT();
  const bubbleClassName = "max-w-[85%] self-start rounded-2xl bg-subtle-strong px-3.5 py-2.5";
  return (
    <View className={props.groupedWithNext ? "mb-1.5 px-1" : "mb-5 px-1"}>
      {props.target === undefined ? (
        <Pressable
          accessibilityHint={gt`Long press to copy`}
          delayLongPress={350}
          onLongPress={() => void tryCopyTextWithHaptic(props.text)}
          className={bubbleClassName}
        >
          {props.children}
        </Pressable>
      ) : (
        <BotReplyActions target={props.target} text={props.text}>
          <Pressable
            accessibilityHint={gt`Long press for reactions and copy`}
            className={bubbleClassName}
          >
            {props.children}
          </Pressable>
        </BotReplyActions>
      )}
      {props.reactions}
    </View>
  );
}
