import { useAtomValue } from "@effect/atom-react";
import {
  type BotChatSessionStart,
  botSessionPillsShown,
  botSessionStatus,
} from "@t3tools/client-runtime/bots";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotSession } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { environmentBotKey, environmentBots } from "../../state/bots.ts";
import { environmentThreadShells } from "../../state/threads.ts";
import { type EnterMotion, EnterView } from "../../ui/enterMotion.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { type Theme, useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { dismissKeyboard } from "../../ui/uikit.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { usePushBotThread } from "./botRoutes.ts";

/** At most this many pills under one message; the rest fold into "+N more". */
const PILLS_SHOWN = 3;
/** Leaves the title half of a phone-width pill; a shorter status never truncates. */
const DETAIL_MAX_WIDTH = 150;

// Pills rise in one after another, then their words fade in, all within 200ms.
const PILL_ENTERING: ReadonlyArray<EnterMotion> = Array.from(
  { length: PILLS_SHOWN },
  (_, index) => ({ duration: 0.16, delay: index * 0.02, translateY: 6 }),
);
const WORDS_ENTERING: EnterMotion = { duration: 0.14, delay: 0.06 };

// Pills that already rose in, so scrolling a reply back into view does not play it again.
const enteredPills = new Set<string>();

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
  }).pipe(Atom.withLabel(`nitro:bot-session-pills:${key}`)),
);

function usePhrase(state: SessionPillState): string {
  const m = useMessages();
  switch (state.status) {
    case "needs-input":
      return m(msg({ context: "what a session a bot started is doing" })`Needs you`);
    case "done":
      return m(msg({ context: "what a session a bot started is doing" })`Done`);
    case "failed":
      return m(msg({ context: "what a session a bot started is doing" })`Failed`);
    case "stopped":
      return m(msg({ context: "what a session a bot started is doing" })`Stopped`);
    case null:
      return m(msg({ context: "what a session a bot started is doing" })`Starting`);
    case "working":
      switch (state.session.activity) {
        case "running":
          return m(msg({ context: "what a session a bot started is doing" })`Running a command`);
        case "building":
          return m(msg({ context: "what a session a bot started is doing" })`Editing files`);
        case "exploring":
          return m(msg({ context: "what a session a bot started is doing" })`Reading files`);
        case "browsing":
          return m(msg({ context: "what a session a bot started is doing" })`Browsing`);
        case "thinking":
          return m(msg({ context: "what a session a bot started is doing" })`Thinking`);
        case "waiting":
          return m(msg({ context: "what a session a bot started is doing" })`Waiting`);
        case undefined:
          return m(msg({ context: "what a session a bot started is doing" })`Working`);
      }
  }
}

function dotColor(theme: Theme, status: SessionStatus): string {
  switch (status) {
    case "needs-input":
      return theme.warningForeground;
    case "failed":
      return theme.danger;
    case "working":
    case null:
      return theme.primary;
    case "stopped":
      return theme.muted;
    case "done":
      return theme.done;
  }
}

const refKey = (ref: ScopedThreadRef) => `${ref.environmentId}:${ref.threadId}`;

function SessionPill(props: { readonly state: SessionPillState; readonly index: number }) {
  const { state } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const phrase = usePhrase(state);
  const nowMs = useNowMinuteMs();
  const openThread = usePushBotThread();
  const elapsedMs =
    state.status === "working" && state.runStartedAt !== null
      ? nowMs - Date.parse(state.runStartedAt)
      : 0;
  const detail = [
    phrase,
    elapsedMs >= 60_000 ? formatWorkingDurationLabel(elapsedMs, m) : null,
    state.session.machine,
  ]
    .filter((part): part is string => typeof part === "string" && part !== "")
    .join(" · ");
  const pillKey = refKey(state.ref);
  const [firstDetail] = useState(detail);
  return (
    <EnterView
      motion={() => {
        if (enteredPills.has(pillKey)) return null;
        enteredPills.add(pillKey);
        return PILL_ENTERING[props.index] ?? null;
      }}
      motionKey={pillKey}
      layout={{ maxWidth: "100%", alignSelf: "flex-start" }}
    >
      <Pressable
        onPress={() => {
          // The bot's chat keeps its keyboard up, which would otherwise stay over the session.
          dismissKeyboard();
          openThread({ ...state.ref, title: state.title });
        }}
        layout={{
          flexDirection: "row",
          alignItems: "center",
          gap: 8,
          minHeight: 36,
          borderWidth: 1,
          paddingLeft: 12,
          paddingRight: 12,
        }}
        style={{ borderColor: theme.border, cornerRadius: 18 }}
      >
        <View
          layout={{ width: 8, height: 8, flexShrink: 0 }}
          style={{ background: dotColor(theme, state.status), cornerRadius: 4 }}
        />
        <Text
          fontSize={size("footnote")}
          color={theme.foreground}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
          layout={{ flexShrink: 1, minWidth: 0 }}
        >
          {state.title}
        </Text>
        <EnterView
          motion={() =>
            detail === firstDetail && enteredPills.has(pillKey) ? null : WORDS_ENTERING
          }
          motionKey={detail}
          layout={{ flexShrink: 0, maxWidth: DETAIL_MAX_WIDTH }}
        >
          <Text
            fontSize={size("footnote")}
            color={theme.secondary}
            numberOfLines={1}
            ellipsizeMode="tail"
            iosRenderer="core-text"
          >
            {detail}
          </Text>
        </EnterView>
      </Pressable>
    </EnterView>
  );
}

/**
 * The sessions the reply above is the latest about. Only what matters shows: those that need the
 * user or failed first, then those at work; the rest fold into the full list. Insets itself like
 * the timeline's own messages.
 */
export function BotSessionPills(props: {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
  readonly onShowAll: () => void;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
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
    <View layout={{ paddingLeft: 16, paddingRight: 16, paddingBottom: 16 }}>
      <View layout={{ maxWidth: "85%", gap: 6 }}>
        {states.slice(0, PILLS_SHOWN).map((state, index) => (
          <SessionPill key={refKey(state.ref)} state={state} index={index} />
        ))}
        {hidden > 0 ? (
          <Pressable
            onPress={props.onShowAll}
            layout={{
              minHeight: 36,
              justifyContent: "center",
              alignSelf: "flex-start",
              paddingLeft: 12,
              paddingRight: 12,
            }}
            style={{ cornerRadius: 18 }}
          >
            <Text fontSize={size("footnote")} color={theme.secondary}>
              {m(msg`+${{ count: hidden }} more`)}
            </Text>
          </Pressable>
        ) : null}
      </View>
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
    if (entry === null) return NO_STARTS;
    const chatStartedAt = get(
      environmentThreadShells.quietThreadShellAtom({
        environmentId: entry.environmentId,
        threadId: entry.bot.threadId,
      }),
    )?.createdAt;
    const next = (entry.bot.sessions ?? [])
      .filter((session) => chatStartedAt !== undefined && session.startedAt >= chatStartedAt)
      .map((session) => ({
        ref: {
          environmentId: session.environmentId ?? entry.environmentId,
          threadId: session.threadId,
        },
        startedAt: session.startedAt,
      }));
    if (
      next.length !== previous.length ||
      next.some(
        (start, index) =>
          start.ref.threadId !== previous[index]?.ref.threadId ||
          start.ref.environmentId !== previous[index].ref.environmentId ||
          start.startedAt !== previous[index].startedAt,
      )
    ) {
      previous = next.length === 0 ? NO_STARTS : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`nitro:bot-session-starts:${key}`));
});

/** The sessions a bot started or watches, for placing them under its replies; none for no bot. */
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
