import { useAtomValue } from "@effect/atom-react";
import {
  type BotAwayGroup,
  type BotAwaySummary,
  botAwayItemKey,
  botAwaySince,
  botAwaySummary,
  botChatTimeBreak,
} from "@t3tools/client-runtime/bots";
import { type BotChatActivity, botChatActivity } from "@t3tools/shared/botChatActivity";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import {
  type ThreadFeedLatestRun,
  threadFeedRunIsUnsettled,
} from "@t3tools/client-runtime/work-log/thread-feed";
import {
  type BotId,
  type BotOkCard,
  type EnvironmentId,
  isCompactionCommandMessage,
  type RunId,
  type ScopedThreadRef,
  ThreadId,
} from "@t3tools/contracts";
import type { BotMessageReactionTarget } from "@t3tools/client-runtime/state/bot-message-reactions";
import * as Haptics from "expo-haptics";
import { useGT, useMessages } from "gt-react-native";
import * as Option from "effect/Option";
import { AsyncResult, Atom } from "effect/reactivity";
import { type ReactNode, useState } from "react";
import { Pressable, View } from "react-native";
import Animated, { Easing, FadeIn, Keyframe, ReduceMotion, ZoomIn } from "react-native-reanimated";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useNowMinuteMs } from "../../lib/clock";
import { tryCopyTextWithHaptic } from "../../lib/copyTextWithHaptic";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { type EnvironmentBot, environmentBots } from "../../state/bots";
import { useQuietThreadShell } from "../../state/entities";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { environmentThreadShells } from "../../state/threads";
import { mobilePreferencesAtom, saveMobilePreferences } from "../../state/preferences";
import { useSelectedThreadFeedTurnItems } from "../../state/use-thread-detail";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../../components/ui/Button";
import type { ThreadFeedRow } from "../threads/pending-thread-feed";
import { BOT_ACTIVITY_LIMIT } from "./BotActivityScreen";
import { alertBotFailure } from "./botFailureAlert";
import { BotReplyReactable } from "./BotMessageReactions";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petSprites";
import { useOpenBotThread } from "./botRoutes";

/** What a bot's chat needs beside its rows. */
export interface BotChatOptions {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly petId: string;
  /** Opens the full timeline, for the work the chat leaves out. */
  readonly onShowWork: () => void;
  /** Opens every session it started or watches. */
  readonly onShowSessions: () => void;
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
  /** Its "needs your OK" cards, oldest first, placed among the messages by when they were asked. */
  okCards: ReadonlyArray<BotOkCard> = [],
  /**
   * The sessions it started or watches. Each goes under the bot's first reply after it began,
   * which says it started, or at the end while that reply is still to come.
   */
  sessions: ReadonlyArray<{ readonly ref: ScopedThreadRef; readonly startedAt: string }> = [],
): ReadonlyArray<ThreadFeedRow> {
  const rows: ThreadFeedRow[] = [];
  let previousMs: number | null = null;
  const push = (entry: ThreadFeedRow) => {
    const atMs = Date.parse(entry.createdAt);
    if (Number.isFinite(atMs)) {
      if (botChatTimeBreak(previousMs, atMs)) {
        rows.push({ type: "bot-time", id: `bot-time:${entry.id}`, createdAt: entry.createdAt });
      }
      previousMs = atMs;
    }
    rows.push(entry);
  };
  let nextCard = 0;
  const pushCardsUntil = (createdAt: string | null) => {
    while (nextCard < okCards.length) {
      const card = okCards[nextCard]!;
      if (createdAt !== null && card.createdAt > createdAt) return;
      push({ type: "bot-ok", id: `bot-ok:${card.id}`, createdAt: card.createdAt, card });
      nextCard += 1;
    }
  };
  // `slice` copies before sorting; Hermes has no `toSorted`.
  const placed = sessions
    .slice()
    .sort((left, right) => left.startedAt.localeCompare(right.startedAt));
  let nextSession = 0;
  const pushSessionsUntil = (createdAt: string | null) => {
    const refs: ScopedThreadRef[] = [];
    while (nextSession < placed.length) {
      const session = placed[nextSession]!;
      if (createdAt !== null && session.startedAt > createdAt) break;
      refs.push(session.ref);
      nextSession += 1;
    }
    const [first] = refs;
    if (first === undefined) return;
    rows.push({
      type: "bot-sessions",
      id: `bot-sessions:${first.environmentId}:${first.threadId}`,
      createdAt: createdAt ?? rows.at(-1)?.createdAt ?? "",
      refs,
    });
  };
  for (const entry of feed) {
    if (!chatEntry(entry)) continue;
    pushCardsUntil(entry.createdAt);
    push(entry);
    if (entry.type === "message" && entry.message.role === "assistant") {
      pushSessionsUntil(entry.createdAt);
    }
  }
  pushCardsUntil(null);
  pushSessionsUntil(null);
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
    <Text className="pb-3 pt-2 text-center text-xs font-t3-medium tabular-nums text-foreground-muted">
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
  const reaction = useAtomValue(
    environmentBots.botReactionAtom(environmentBotKey(props.chat.environmentId, props.chat.botId)),
  );
  const state =
    reaction ??
    (props.activity.kind === "exploring" || props.activity.kind === "browsing"
      ? "searching"
      : props.activity.kind === "thinking" || props.activity.kind === "waiting"
        ? "thinking"
        : "working");
  return (
    <Animated.View entering={BOT_PILL_ENTERING} className="mb-3 self-start">
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`${{ label }}. Show work`}
        onPress={props.chat.onShowWork}
        className="min-h-10 flex-row items-center gap-1.5 rounded-full border border-border ps-1.5 pe-3 active:opacity-70"
      >
        <BotPetAvatar pet={pet} state={state} size={26} loop={reaction !== null} />
        <Animated.View key={label} entering={BOT_WORDS_ENTERING}>
          <Text className="text-sm text-foreground-secondary">{label}</Text>
        </Animated.View>
      </Pressable>
    </Animated.View>
  );
}

// The user's bubbles round at 20 too; replies in a run share tighter corners on the left.
const BUBBLE_RADIUS = 20;
const GROUPED_CORNER_RADIUS = 6;

// A status pill grows in and its words fade in after; a new reply opens out of its corner; the
// user's message rises out of the composer. All one-shot, and still with Reduce Motion.
const BOT_PILL_ENTERING = ZoomIn.duration(260).reduceMotion(ReduceMotion.System);
const BOT_WORDS_ENTERING = FadeIn.delay(120).duration(220).reduceMotion(ReduceMotion.System);
const BOT_REPLY_ENTERING = new Keyframe({
  0: { opacity: 0, transform: [{ translateX: -24 }, { translateY: 16 }, { scale: 0.7 }] },
  100: {
    opacity: 1,
    transform: [{ translateX: 0 }, { translateY: 0 }, { scale: 1 }],
    easing: Easing.out(Easing.cubic),
  },
})
  .duration(300)
  .reduceMotion(ReduceMotion.System);
export const BOT_SENT_ENTERING = new Keyframe({
  0: { opacity: 0.4, transform: [{ translateY: 56 }, { scale: 0.96 }] },
  100: {
    opacity: 1,
    transform: [{ translateY: 0 }, { scale: 1 }],
    easing: Easing.bezier(0.32, 0.72, 0, 1),
  },
})
  .duration(340)
  .reduceMotion(ReduceMotion.System);

/**
 * A reply from the bot as a bubble on the left. With `target`, a long press opens its reactions
 * and Copy, and its reactions sit on its corner; without one a long press copies.
 */
export function BotReplyBubble(props: {
  readonly text: string;
  readonly groupedWithPrevious: boolean;
  readonly groupedWithNext: boolean;
  readonly children: ReactNode;
  readonly target?: BotMessageReactionTarget;
  /** A reply that just arrived opens out of its corner. */
  readonly enterAnimated?: boolean;
}) {
  const gt = useGT();
  const bubbleClassName = "max-w-[85%] self-start border-continuous bg-grouped-card px-3.5 py-2.5";
  const bubbleStyle = {
    borderRadius: BUBBLE_RADIUS,
    borderTopLeftRadius: props.groupedWithPrevious ? GROUPED_CORNER_RADIUS : BUBBLE_RADIUS,
    borderBottomLeftRadius: props.groupedWithNext ? GROUPED_CORNER_RADIUS : BUBBLE_RADIUS,
  };
  const hint = gt`Long press to copy`;
  return (
    <Animated.View
      className={props.groupedWithNext ? "mb-1 px-1" : "mb-5 px-1"}
      {...(props.enterAnimated === true ? { entering: BOT_REPLY_ENTERING } : {})}
    >
      {props.target === undefined ? (
        <Pressable
          accessibilityHint={hint}
          delayLongPress={350}
          onLongPress={() => void tryCopyTextWithHaptic(props.text)}
          className={bubbleClassName}
          style={bubbleStyle}
        >
          {props.children}
        </Pressable>
      ) : (
        <BotReplyReactable
          target={props.target}
          text={props.text}
          hint={hint}
          bubbleClassName={bubbleClassName}
          bubbleStyle={bubbleStyle}
        >
          {props.children}
        </BotReplyReactable>
      )}
    </Animated.View>
  );
}

// Each of the bot's sessions with its shell, null where this app cannot see it.
const botSessionShellsAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBots.botAtom(key));
    if (entry === null) return [];
    return (entry.bot.sessions ?? []).map((session) => ({
      session,
      shell: get(
        environmentThreadShells.quietThreadShellAtom({
          environmentId: session.environmentId ?? entry.environmentId,
          threadId: session.threadId,
        }),
      ),
    }));
  }),
);

/**
 * What the bot did while the user was away from its chat, read once as the chat opens. Goes on
 * Dismiss and once the user writes; the next open starts a new period from that visit.
 */
export function BotAwayCard(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const shell = useQuietThreadShell({
    environmentId: entry.environmentId,
    threadId: entry.bot.threadId,
  });
  const nowMs = useNowMinuteMs();
  const [sinceMs, setSinceMs] = useState<number | null | undefined>(undefined);
  const [dismissed, setDismissed] = useState(false);
  // Taken from the first shell seen, before this visit moves the watermark.
  if (shell !== null && sinceMs === undefined) {
    setSinceMs(
      botAwaySince({
        lastVisitedAt: shell.lastVisitedAt,
        lastUserMessageAt: shell.latestUserAuthoredMessageAt,
        nowMs,
      }),
    );
  }
  const wroteSince =
    sinceMs != null &&
    shell?.latestUserAuthoredMessageAt != null &&
    Date.parse(shell.latestUserAuthoredMessageAt) > sinceMs;
  const open = sinceMs != null && !dismissed && !wroteSince;
  const sessions = useAtomValue(
    botSessionShellsAtom(environmentBotKey(entry.environmentId, entry.bot.id)),
  );
  const activity = useEnvironmentQuery(
    open
      ? serverEnvironment.botActivity({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, limit: BOT_ACTIVITY_LIMIT },
        })
      : null,
  );
  if (!open || activity.data === null) return null;
  const summary = botAwaySummary({
    sinceMs,
    sessions,
    activity: activity.data.entries,
    recentRuns: entry.bot.recentRuns,
  });
  if (summary === null) return null;
  return <BotAwayCardView entry={entry} summary={summary} onDismiss={() => setDismissed(true)} />;
}

function BotAwayCardView(props: {
  readonly entry: EnvironmentBot;
  readonly summary: BotAwaySummary;
  readonly onDismiss: () => void;
}) {
  const gt = useGT();
  const { summary } = props;
  const groups: ReadonlyArray<readonly [string, BotAwayGroup]> = [
    [gt({ context: "sessions a bot started or watches" })`Waiting on you`, summary.waiting],
    [gt({ context: "sessions a bot started or watches" })`Failed`, summary.failed],
    [gt({ context: "sessions a bot started or watches" })`Stuck`, summary.stuck],
    [gt({ context: "sessions a bot started or watches" })`Finished`, summary.finished],
    [gt({ context: "approvals and questions a bot answered" })`Answered for you`, summary.answered],
    [gt({ context: "secrets a bot handed to sessions" })`Gave secrets`, summary.secrets],
    [gt({ context: "messages a bot sent to sessions" })`Sent follow-ups`, summary.followUps],
  ];
  return (
    <View className="mb-5 px-1">
      <View className="max-w-[85%] self-start rounded-[20px] border-continuous bg-grouped-card py-2 pl-3.5 pr-1.5">
        <View className="flex-row items-center justify-between gap-2">
          <Text className="min-w-0 shrink text-sm font-t3-semibold text-foreground">
            {gt`While you were away`}
          </Text>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={gt`Dismiss`}
            hitSlop={8}
            onPress={props.onDismiss}
            className="h-7 w-7 items-center justify-center rounded-full active:bg-subtle"
          >
            <SymbolView
              name="xmark"
              size={12}
              tintColorClassName="accent-icon"
              type="monochrome"
              weight="semibold"
            />
          </Pressable>
        </View>
        <View className="gap-2 pb-1.5 pr-2">
          {groups.map(([label, group]) =>
            group.count === 0 ? null : (
              <AwayGroupRow key={label} entry={props.entry} label={label} group={group} />
            ),
          )}
        </View>
      </View>
    </View>
  );
}

function AwayGroupRow(props: {
  readonly entry: EnvironmentBot;
  readonly label: string;
  readonly group: BotAwayGroup;
}) {
  const openThread = useOpenBotThread();
  return (
    <View>
      <Text className="text-sm text-foreground-secondary">
        {props.label}{" "}
        <Text className="text-sm font-t3-semibold text-foreground">{props.group.count}</Text>
      </Text>
      <View className="flex-row flex-wrap gap-x-3">
        {props.group.items.map((item) => {
          const threadId = item.threadId;
          return threadId === null ? (
            <Text key={botAwayItemKey(item)} numberOfLines={1} className="text-sm text-foreground">
              {item.title}
            </Text>
          ) : (
            <Pressable
              key={threadId}
              accessibilityRole="link"
              hitSlop={{ top: 6, bottom: 6 }}
              onPress={() =>
                openThread({
                  environmentId: item.environmentId ?? props.entry.environmentId,
                  threadId,
                })
              }
              className="max-w-full active:opacity-60"
            >
              <Text numberOfLines={1} className="text-sm text-foreground underline">
                {item.title}
              </Text>
            </Pressable>
          );
        })}
        {props.group.more > 0 ? (
          <Text className="text-sm text-foreground-secondary">+{props.group.more}</Text>
        ) : null}
      </View>
    </View>
  );
}

const NO_CARDS: ReadonlyArray<BotOkCard> = [];
const noCardsAtom = Atom.make(AsyncResult.success({ cards: NO_CARDS }));

/** The bot thread's "needs your OK" cards, oldest first; none outside a bot's chat. */
export function useBotOkCards(
  environmentId: EnvironmentId,
  threadId: ThreadId | null,
): ReadonlyArray<BotOkCard> {
  const result = useAtomValue(
    threadId === null
      ? noCardsAtom
      : serverEnvironment.botOkCards({ environmentId, input: { threadId } }),
  );
  return Option.match(AsyncResult.value(result), {
    onNone: () => NO_CARDS,
    onSome: (value) => value.cards,
  });
}

const shortWeekdayFormatters = new Map<string, Intl.DateTimeFormat>();

// A stored wall time names no date or zone, so it is formatted in UTC where nothing shifts it.
function useRoutineLabel(routine: NonNullable<BotOkCard["routine"]>): string {
  const gt = useGT();
  const locale = useFormattingLocale();
  const [hours, minutes] = routine.timeOfDay.split(":").map(Number);
  const time = cachedFormatter(timeFormatters, `${locale}:utc`, {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  }).format(new Date(Date.UTC(2000, 0, 1, hours ?? 9, minutes ?? 0)));
  const weekdays = [...new Set(routine.weekdays ?? [])].sort((a, b) => a - b);
  if (weekdays.length === 0 || weekdays.length === 7) return gt`Every day at ${{ time }}`;
  const weekday = cachedFormatter(shortWeekdayFormatters, locale, {
    weekday: "short",
    timeZone: "UTC",
  });
  // 2024-01-07 was a Sunday.
  const days = weekdays.map((day) => weekday.format(new Date(Date.UTC(2024, 0, 7 + day))));
  return gt`${{ days: days.join(", ") }} at ${{ time }}`;
}

function BotOkRoutineLine(props: { readonly routine: NonNullable<BotOkCard["routine"]> }) {
  const label = useRoutineLabel(props.routine);
  return <Text className="mt-0.5 text-sm text-foreground-secondary">{label}</Text>;
}

/** An action the bot prepared: one tap to do it or not, then how the user answered. */
export function BotOkCardBubble(props: {
  readonly environmentId: EnvironmentId;
  readonly card: BotOkCard;
  readonly onOpenLink: (href: string) => void;
}) {
  const { card, environmentId } = props;
  const gt = useGT();
  const m = useMessages();
  const locale = useFormattingLocale();
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
  const answerOk = useAtomCommand(serverEnvironment.answerBotOk, "bot answer ok");
  // The answer on its way, so its button spins and the other waits.
  const [answering, setAnswering] = useState<"approve" | "decline" | null>(null);
  const answer = async (approve: boolean) => {
    void Haptics.impactAsync(
      approve ? Haptics.ImpactFeedbackStyle.Medium : Haptics.ImpactFeedbackStyle.Light,
    );
    setAnswering(approve ? "approve" : "decline");
    const result = await answerOk({
      environmentId,
      input: { botId: card.botId, cardId: card.id, approve },
    });
    setAnswering(null);
    alertBotFailure(approve ? gt`Could not do it` : gt`Could not answer`, result, m);
  };
  const time =
    card.answeredAt === null
      ? ""
      : cachedFormatter(timeFormatters, locale, { hour: "numeric", minute: "2-digit" }).format(
          new Date(card.answeredAt),
        );
  const outcome =
    card.status === "approved"
      ? card.routine === undefined
        ? gt`You approved · ${{ time }}`
        : gt`Routine made · ${{ time }}`
      : card.status === "declined"
        ? gt`You said not now · ${{ time }}`
        : null;
  return (
    <View className="mb-5 px-1">
      <View className="max-w-[85%] self-start rounded-[20px] border-continuous border border-border bg-card px-4 py-3.5">
        <Text className="text-base font-t3-semibold text-foreground">{card.title}</Text>
        {card.routine === undefined ? null : <BotOkRoutineLine routine={card.routine} />}
        {card.detail === undefined ? null : (
          <Text className="mt-1 text-sm text-foreground">{card.detail}</Text>
        )}
        {card.link === undefined ? null : (
          <Pressable
            accessibilityRole="link"
            hitSlop={8}
            onPress={() => props.onOpenLink(card.link!)}
            className="mt-1 self-start py-1 active:opacity-60"
          >
            <Text className="text-sm text-primary-text">{gt({
              context: "verb, opens a link",
            })`Open`}</Text>
          </Pressable>
        )}
        {outcome !== null ? (
          <Text className="mt-2 text-xs tabular-nums text-foreground-secondary">{outcome}</Text>
        ) : canAnswer ? (
          <View className="mt-3.5 flex-row flex-wrap gap-2">
            <Button
              label={gt`Do it`}
              tone="primary"
              loading={answering === "approve"}
              disabled={answering !== null}
              onPress={() => void answer(true)}
            />
            <Button
              label={gt`Not now`}
              loading={answering === "decline"}
              disabled={answering !== null}
              onPress={() => void answer(false)}
            />
          </View>
        ) : (
          <Text className="mt-2 text-xs text-foreground-secondary">{gt`Waiting for an OK`}</Text>
        )}
      </View>
    </View>
  );
}
