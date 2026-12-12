import { useAtomValue } from "@effect/atom-react";
import { botSessionStatus } from "@t3tools/client-runtime/bots";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { BotId, BotSession, EnvironmentId, ScopedThreadRef } from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react-native";
import { Atom } from "effect/reactivity";
import { Pressable, View } from "react-native";
import Animated, { FadeIn, ReduceMotion, ZoomIn } from "react-native-reanimated";

import { AppText as Text } from "../../components/ui/AppText";
import { useNowMinuteMs } from "../../lib/clock";
import { cn } from "../../lib/cn";
import { environmentBots } from "../../state/bots";
import { environmentThreadShells } from "../../state/threads";
import { useOpenBotThread } from "./botRoutes";

// A pill grows in, then its words fade in after it; both skip with Reduce Motion.
const PILL_ENTERING = ZoomIn.duration(260).reduceMotion(ReduceMotion.System);
const WORDS_ENTERING = FadeIn.delay(120).duration(220).reduceMotion(ReduceMotion.System);

/** At most this many pills under one message; the rest fold into "+N more". */
const PILLS_SHOWN = 3;

type SessionStatus = "needs-input" | "working" | "done" | "failed" | "stopped" | null;

interface SessionPillState {
  readonly session: BotSession;
  readonly ref: ScopedThreadRef;
  readonly title: string;
  readonly status: SessionStatus;
  readonly runStartedAt: string | null;
}

// What needs the user first, then what still moves, then what is over.
const STATUS_RANK: Record<NonNullable<SessionStatus> | "starting", number> = {
  "needs-input": 0,
  failed: 1,
  working: 2,
  starting: 3,
  stopped: 4,
  done: 5,
};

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

function SessionPill(props: { readonly state: SessionPillState }) {
  const { state } = props;
  const resolve = useMessages();
  const phrase = usePhrase(state);
  const nowMs = useNowMinuteMs(state.status === "working");
  const openThread = useOpenBotThread();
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
    <Animated.View entering={PILL_ENTERING}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${state.title}, ${detail}`}
        onPress={() =>
          openThread({ environmentId: state.ref.environmentId, threadId: state.ref.threadId })
        }
        className="min-h-9 max-w-full flex-row items-center gap-2 self-start rounded-full border border-border px-3 active:opacity-70"
      >
        <View className={cn("size-2 rounded-full", DOT_CLASS[state.status ?? "starting"])} />
        <Text className="min-w-0 shrink text-sm text-foreground" numberOfLines={1}>
          {state.title}
        </Text>
        <Animated.View key={detail} entering={WORDS_ENTERING}>
          <Text className="text-sm text-foreground-secondary" numberOfLines={1}>
            {detail}
          </Text>
        </Animated.View>
      </Pressable>
    </Animated.View>
  );
}

/**
 * The sessions a bot's reply started, under it. Only what matters shows: those that need the
 * user or failed first, then those at work; the rest fold into the full list.
 */
export function BotSessionPills(props: {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
  readonly onShowAll: () => void;
}) {
  const gt = useGT();
  const all = useAtomValue(
    sessionPillStatesAtom(environmentBotKey(props.environmentId, props.botId)),
  );
  const states = all
    .filter((state) =>
      props.refs.some(
        (ref) =>
          ref.threadId === state.ref.threadId && ref.environmentId === state.ref.environmentId,
      ),
    )
    // `filter` returned a new array; Hermes has no `toSorted`.
    .sort(
      (left, right) =>
        STATUS_RANK[left.status ?? "starting"] - STATUS_RANK[right.status ?? "starting"],
    );
  if (states.length === 0) return null;
  const hidden = states.length - PILLS_SHOWN;
  return (
    <View className="mb-5 max-w-[85%] gap-1.5 px-1">
      {states.slice(0, PILLS_SHOWN).map((state) => (
        <SessionPill key={`${state.ref.environmentId}:${state.ref.threadId}`} state={state} />
      ))}
      {hidden > 0 ? (
        <Pressable
          accessibilityRole="button"
          onPress={props.onShowAll}
          className="min-h-9 justify-center self-start px-3 active:opacity-70"
        >
          <Text className="text-sm text-foreground-secondary">
            {gt`+${{ count: hidden }} more`}
          </Text>
        </Pressable>
      ) : null}
    </View>
  );
}

interface SessionStart {
  readonly ref: ScopedThreadRef;
  readonly startedAt: string;
}

const NO_STARTS: ReadonlyArray<SessionStart> = [];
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
): ReadonlyArray<SessionStart> {
  return useAtomValue(
    environmentId === null || botId === null
      ? noStartsAtom
      : sessionStartsAtom(environmentBotKey(environmentId, botId)),
  );
}
