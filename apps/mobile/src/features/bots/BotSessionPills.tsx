import { useAtomValue } from "@effect/atom-react";
import {
  type BotChatSessionStart,
  botSessionPillsShown,
  botSessionStatus,
} from "@t3tools/client-runtime/bots";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotSession } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";
import { Platform, Pressable, View } from "react-native";
import Animated, { Easing, FadeIn, Keyframe, ReduceMotion } from "react-native-reanimated";

import { AppText as Text } from "../../components/ui/AppText";
import { iosPressedClassName, useAndroidRipple } from "../../components/ui/useAndroidRipple";
import { useNowMinuteMs } from "../../lib/clock";
import { cn } from "../../lib/cn";
import { environmentBots } from "../../state/bots";
import { environmentThreadShells } from "../../state/threads";
import { useDrillIntoBotThread } from "./botRoutes";

/** At most this many pills under one message; the rest fold into "+N more". */
const PILLS_SHOWN = 3;

// Pills rise in one after another, then their words fade in, all within 200ms; both skip with
// Reduce Motion.
const PILL_ENTERING = Array.from({ length: PILLS_SHOWN }, (_, index) =>
  new Keyframe({
    0: { opacity: 0, transform: [{ translateY: 6 }] },
    100: { opacity: 1, transform: [{ translateY: 0 }], easing: Easing.out(Easing.cubic) },
  })
    .delay(index * 20)
    .duration(160)
    .reduceMotion(ReduceMotion.System),
);
const WORDS_ENTERING = FadeIn.delay(60).duration(140).reduceMotion(ReduceMotion.System);

type SessionStatus = "needs-input" | "working" | "done" | "failed" | "stopped" | null;

interface SessionPillState {
  readonly session: BotSession;
  readonly ref: ScopedThreadRef;
  readonly title: string;
  readonly status: SessionStatus;
  readonly runStartedAt: string | null;
}

// Each of the bot's sessions with how it is going; one atom per bot.
const sessionPillStatesAtom = Atom.family((key: string) =>
  Atom.make((get): ReadonlyArray<SessionPillState> => {
    const entry = get(environmentBots.botAtom(key));
    if (entry === null) return [];
    return (entry.bot.sessions ?? []).map((session) => {
      const ref = {
        environmentId: session.environmentId ?? entry.environmentId,
        threadId: session.threadId,
      };
      const shell = get(environmentThreadShells.quietThreadShellAtom(ref));
      const status = shell === null ? null : botSessionStatus(shell);
      return {
        session,
        ref,
        title: shell?.title ?? session.title,
        status: status === "stopped" && shell?.latestRun?.status === "failed" ? "failed" : status,
        runStartedAt: shell?.runtime?.activityStartedAt ?? shell?.latestRun?.startedAt ?? null,
      };
    });
  }),
);

function usePhrase(state: SessionPillState): string {
  const gt = useGT();
  switch (state.status) {
    case "needs-input":
      return gt({ context: "what a session a bot started is doing" })`Needs you`;
    case "done":
      return gt({ context: "what a session a bot started is doing" })`Done`;
    case "failed":
      return gt({ context: "what a session a bot started is doing" })`Failed`;
    case "stopped":
      return gt({ context: "what a session a bot started is doing" })`Stopped`;
    case null:
      return gt({ context: "what a session a bot started is doing" })`Starting`;
    case "working":
      switch (state.session.activity) {
        case "running":
          return gt({ context: "what a session a bot started is doing" })`Running a command`;
        case "building":
          return gt({ context: "what a session a bot started is doing" })`Editing files`;
        case "exploring":
          return gt({ context: "what a session a bot started is doing" })`Reading files`;
        case "browsing":
          return gt({ context: "what a session a bot started is doing" })`Browsing`;
        case "thinking":
          return gt({ context: "what a session a bot started is doing" })`Thinking`;
        case "waiting":
          return gt({ context: "what a session a bot started is doing" })`Waiting`;
        case undefined:
          return gt({ context: "what a session a bot started is doing" })`Working`;
      }
  }
}

const DOT_CLASS: Record<NonNullable<SessionStatus> | "starting", string> = {
  "needs-input": "bg-warning",
  failed: "bg-destructive",
  working: "bg-primary",
  starting: "bg-primary",
  stopped: "bg-foreground-muted",
  done: "bg-success",
};

function SessionPill(props: { readonly state: SessionPillState; readonly index: number }) {
  const { state } = props;
  const resolve = useMessages();
  const phrase = usePhrase(state);
  const nowMs = useNowMinuteMs(state.status === "working");
  const openThread = useDrillIntoBotThread();
  const ripple = useAndroidRipple();
  const elapsedMs =
    state.status === "working" && state.runStartedAt !== null
      ? nowMs - Date.parse(state.runStartedAt)
      : 0;
  const detail = [
    phrase,
    elapsedMs >= 60_000 ? formatWorkingDurationLabel(elapsedMs, resolve) : null,
    state.session.machine,
  ]
    .filter((part): part is string => typeof part === "string" && part !== "")
    .join(" · ");
  return (
    <Animated.View entering={PILL_ENTERING[props.index]}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${state.title}, ${detail}`}
        onPress={() =>
          openThread({ environmentId: state.ref.environmentId, threadId: state.ref.threadId })
        }
        android_ripple={ripple}
        unstable_pressDelay={Platform.OS === "android" ? 50 : undefined}
        className={cn(
          "min-h-9 max-w-full flex-row items-center gap-2 self-start rounded-full border border-border px-3 android:overflow-hidden",
          iosPressedClassName,
        )}
      >
        <View className={cn("size-2 rounded-full", DOT_CLASS[state.status ?? "starting"])} />
        <Text className="min-w-0 shrink text-sm text-foreground" numberOfLines={1}>
          {state.title}
        </Text>
        {/* Capped so a long status leaves the title room; a short one never truncates. */}
        <Animated.View key={detail} entering={WORDS_ENTERING} className="max-w-[50%]">
          <Text className="text-sm text-foreground-secondary" numberOfLines={1}>
            {detail}
          </Text>
        </Animated.View>
      </Pressable>
    </Animated.View>
  );
}

/**
 * The sessions the reply above is the latest about. Only what matters shows: those that need the
 * user or failed first, then those at work; the rest fold into the full list.
 */
export function BotSessionPills(props: {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
  readonly onShowAll: () => void;
}) {
  const gt = useGT();
  const ripple = useAndroidRipple();
  const all = useAtomValue(
    sessionPillStatesAtom(environmentBotKey(props.environmentId, props.botId)),
  );
  const states = botSessionPillsShown(
    all.filter((state) =>
      props.refs.some(
        (ref) =>
          ref.threadId === state.ref.threadId && ref.environmentId === state.ref.environmentId,
      ),
    ),
  );
  if (states.length === 0) return null;
  const hidden = states.length - PILLS_SHOWN;
  return (
    <View className="mb-5 max-w-[85%] gap-1.5 px-1">
      {states.slice(0, PILLS_SHOWN).map((state, index) => (
        <SessionPill
          key={`${state.ref.environmentId}:${state.ref.threadId}`}
          state={state}
          index={index}
        />
      ))}
      {hidden > 0 ? (
        <Pressable
          accessibilityRole="button"
          onPress={props.onShowAll}
          android_ripple={ripple}
          unstable_pressDelay={Platform.OS === "android" ? 50 : undefined}
          className={cn(
            "min-h-9 justify-center self-start px-3 android:overflow-hidden android:rounded-full",
            iosPressedClassName,
          )}
        >
          <Text className="text-sm text-foreground-secondary">
            {gt`+${{ count: hidden }} more`}
          </Text>
        </Pressable>
      ) : null}
    </View>
  );
}

const NO_STARTS: ReadonlyArray<BotChatSessionStart> = [];
const noStartsAtom = Atom.make(NO_STARTS);

// Where its sessions sit in its chat; a new array only when one is added or dropped, not as they work.
// Sessions from before its chat began (a cleared chat) have no message to sit under.
const sessionStartsAtom = Atom.family((key: string) => {
  let previous = NO_STARTS;
  return Atom.make((get) => {
    const entry = get(environmentBots.botAtom(key));
    const chatStartedAt =
      entry === null
        ? null
        : (get(
            environmentThreadShells.quietThreadShellAtom({
              environmentId: entry.environmentId,
              threadId: entry.bot.threadId,
            }),
          )?.createdAt ?? null);
    const sessions = (entry?.bot.sessions ?? []).filter(
      (session) => chatStartedAt !== null && session.startedAt >= chatStartedAt,
    );
    const next = sessions.map((session) => ({
      ref: {
        environmentId: session.environmentId ?? entry!.environmentId,
        threadId: session.threadId,
      },
      startedAt: session.startedAt,
    }));
    if (
      next.length !== previous.length ||
      next.some(
        (start, index) =>
          start.ref.threadId !== previous[index]!.ref.threadId ||
          start.ref.environmentId !== previous[index]!.ref.environmentId ||
          start.startedAt !== previous[index]!.startedAt,
      )
    ) {
      previous = next.length === 0 ? NO_STARTS : next;
    }
    return previous;
  });
});

/** Null ids, outside a bot's chat, read none. */
export function useBotSessionStarts(
  environmentId: EnvironmentId | null,
  botId: BotId | null,
): ReadonlyArray<BotChatSessionStart> {
  return useAtomValue(
    environmentId === null || botId === null
      ? noStartsAtom
      : sessionStartsAtom(environmentBotKey(environmentId, botId)),
  );
}
