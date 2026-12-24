import { botSessionPillsShown } from "@t3tools/client-runtime/bots";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { Link } from "@tanstack/react-router";
import { useGT, useMessages } from "gt-react";
import {
  CheckIcon,
  CircleAlertIcon,
  FilePenLineIcon,
  GlobeIcon,
  HourglassIcon,
  SearchIcon,
  SquareIcon,
  SquareTerminalIcon,
  XIcon,
} from "~/lib/icons";
import type { ReactNode } from "react";

import { cn } from "~/lib/utils";
import { riseEntrance } from "./botChatMotion";
import { useNowMinute } from "../../hooks/useNowMinute";
import { type BotSessionState, useBotSessionStatesOf } from "../../state/bots";
import { buildThreadRouteParams } from "../../threadRoutes";
import { useRightPanelStore } from "../../rightPanelStore";

/** At most this many pills under one message; the rest fold into "+N more". */
const PILLS_SHOWN = 3;

/** What a session a bot started is doing, in a few words. */
export function useBotSessionPhrase(state: BotSessionState): string {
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
      switch (state.activity) {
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
        case null:
          return gt({ context: "what a session a bot started is doing" })`Working`;
      }
  }
}

export function BotSessionStatusIcon({ state }: { readonly state: BotSessionState }) {
  const className = "size-3.5 shrink-0";
  switch (state.status) {
    case "needs-input":
      return <CircleAlertIcon aria-hidden className={cn(className, "text-warning")} />;
    case "done":
      return <CheckIcon aria-hidden className={cn(className, "text-success")} />;
    case "failed":
      return <XIcon aria-hidden className={cn(className, "text-destructive")} />;
    case "stopped":
      return <SquareIcon aria-hidden className={className} />;
    case null:
      return <span aria-hidden className="mx-1 size-1.5 shrink-0 rounded-full bg-info" />;
    case "working":
      switch (state.activity) {
        case "running":
          return <SquareTerminalIcon aria-hidden className={className} />;
        case "building":
          return <FilePenLineIcon aria-hidden className={className} />;
        case "exploring":
          return <SearchIcon aria-hidden className={className} />;
        case "browsing":
          return <GlobeIcon aria-hidden className={className} />;
        case "waiting":
          return <HourglassIcon aria-hidden className={className} />;
        default:
          return <span aria-hidden className="mx-1 size-1.5 shrink-0 rounded-full bg-info" />;
      }
  }
}

/** Words that fade in one by one, again whenever the text changes; the sixth brings the rest. */
export function BotChatWords({ text }: { readonly text: string }) {
  const words = text.split(" ");
  const runs = words.length > 6 ? [...words.slice(0, 5), words.slice(5).join(" ")] : words;
  return (
    <span key={text}>
      {runs.map((run, index) => (
        <span
          // oxlint-disable-next-line react/no-array-index-key -- words repeat; the text keys the whole run
          key={index}
          className="t3-bot-word-in"
          style={{ animationDelay: `${120 + index * 70}ms` }}
        >
          {index === 0 ? run : ` ${run}`}
        </span>
      ))}
    </span>
  );
}

/** How long its run has gone, once it passes a minute; ticks once a minute. */
function useRunMinutes(state: BotSessionState): string | null {
  const now = useNowMinute();
  const resolve = useMessages();
  if (state.status !== "working" || state.runStartedAt === null) return null;
  // The tick is a UTC minute without its zone, such as "2026-12-12T11:09".
  const elapsedMs = Date.parse(`${now}:00Z`) - Date.parse(state.runStartedAt);
  return elapsedMs >= 60_000 ? formatWorkingDurationLabel(elapsedMs, resolve) : null;
}

/** One session as a pill: what it is, what it does now, and a way into it. */
function BotSessionPill({
  state,
  index,
}: {
  readonly state: BotSessionState;
  readonly index: number;
}) {
  const phrase = useBotSessionPhrase(state);
  const minutes = useRunMinutes(state);
  const detail = [phrase, minutes, state.session.machine]
    .filter((part): part is string => typeof part === "string" && part !== "")
    .join(" · ");
  return (
    <Link
      ref={riseEntrance(
        `session:${state.ref.environmentId}:${state.ref.threadId}`,
        state.session.startedAt,
        index * 40,
      )}
      to="/$environmentId/$threadId"
      params={buildThreadRouteParams(state.ref)}
      className="inline-flex h-8 max-w-full min-w-0 items-center gap-2 rounded-full border border-border px-3 text-muted-foreground text-sm outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
      data-bot-session-pill={state.status ?? "starting"}
    >
      <BotSessionStatusIcon state={state} />
      <span className="min-w-0 truncate text-foreground">{state.title}</span>
      <span className="shrink-0">
        <BotChatWords text={detail} />
      </span>
    </Link>
  );
}

/**
 * The sessions the reply above is the latest about. Only what matters shows: those that need the
 * user or failed first, then those at work; the rest fold into one link to the full list.
 */
export function BotSessionPills({
  environmentId,
  botId,
  botThreadRef,
  refs,
}: {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly botThreadRef: ScopedThreadRef;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
}) {
  const gt = useGT();
  const all = useBotSessionStatesOf(environmentId, botId);
  const states = botSessionPillsShown(
    all.filter((state) =>
      refs.some(
        (ref) =>
          ref.threadId === state.ref.threadId && ref.environmentId === state.ref.environmentId,
      ),
    ),
  );
  if (states.length === 0) return null;
  const hidden = states.length - PILLS_SHOWN;
  return (
    <PillStack>
      {states.slice(0, PILLS_SHOWN).map((state, index) => (
        <BotSessionPill
          key={`${state.ref.environmentId}:${state.ref.threadId}`}
          state={state}
          index={index}
        />
      ))}
      {hidden > 0 ? (
        <button
          type="button"
          className="inline-flex h-8 items-center rounded-full px-3 text-muted-foreground text-sm hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
          onClick={() => useRightPanelStore.getState().openBotSection(botThreadRef, "sessions")}
        >
          {gt`+${{ count: hidden }} more`}
        </button>
      ) : null}
    </PillStack>
  );
}

function PillStack({ children }: { readonly children: ReactNode }) {
  return <div className="flex max-w-[85%] flex-wrap items-center gap-1.5 pb-5">{children}</div>;
}
