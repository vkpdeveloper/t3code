import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotSession, BotSessionActivity } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import {
  BOT_READY,
  botOrderRank,
  type BotStatus,
  resolveBotStatus,
  sameBotStatus,
} from "../botStatus.ts";
import { botSessionStatus, botUnreadCount, botWorkingSinceMs } from "../bots.ts";
import type { EnvironmentConnectionPhase } from "../connection/presentation.ts";
import { environmentBotKey, type EnvironmentBot } from "./bots.ts";
import type { EnvironmentThreadShell } from "./models.ts";

export interface BotSessionState {
  readonly session: BotSession;
  readonly ref: ScopedThreadRef;
  readonly title: string;
  /** Null before it has run, or while this client does not have its thread. */
  readonly status: "needs-input" | "working" | "done" | "failed" | "stopped" | null;
  /** What its run does now, while it works; null where the server does not say. */
  readonly activity: BotSessionActivity | null;
  /** When its current or latest run started, and when the latest ended. */
  readonly runStartedAt: string | null;
  readonly runEndedAt: string | null;
}

const SESSION_STATUS_ORDER: ReadonlyArray<BotSessionState["status"]> = [
  "needs-input",
  "working",
  "failed",
  "done",
  "stopped",
  null,
];
/** Sorts what needs the user first; equals stay as they come. */
export const bySessionStatus = (
  left: Pick<BotSessionState, "status">,
  right: Pick<BotSessionState, "status">,
) => SESSION_STATUS_ORDER.indexOf(left.status) - SESSION_STATUS_ORDER.indexOf(right.status);

const NO_SESSIONS: ReadonlyArray<BotSessionState> = [];
const NO_KEYS: ReadonlyArray<string> = [];

// A dropped connection is often back within seconds; a bot is not called offline before this.
const MACHINE_AWAY_AFTER_MS = 10_000;

const sameSessionState = (left: BotSessionState, right: BotSessionState | undefined) =>
  right !== undefined &&
  left.session === right.session &&
  left.title === right.title &&
  left.status === right.status &&
  left.runStartedAt === right.runStartedAt &&
  left.runEndedAt === right.runEndedAt;

const keepSameKeys = (
  self: Option.Option<ReadonlyArray<string>>,
  next: ReadonlyArray<string>,
): ReadonlyArray<string> => {
  const previous = Option.getOrElse(self, () => NO_KEYS);
  return next.length === previous.length && next.every((key, index) => key === previous[index])
    ? previous
    : next;
};

/**
 * Each bot's status, unread count and place in the list. Every atom keeps its value until it
 * changes, so an event of one bot re-renders only what shows that bot.
 */
export function createBotStatusAtoms(input: {
  /** In the usual order. */
  readonly environmentBotsAtom: Atom.Atom<ReadonlyArray<EnvironmentBot>>;
  /** The quiet shell: it changes with a run, not with each token. */
  readonly threadShellAtom: (ref: ScopedThreadRef) => Atom.Atom<EnvironmentThreadShell | null>;
  /** `environmentPresentations.connectionPhaseAtom`. */
  readonly connectionStateAtom: (
    environmentId: EnvironmentId,
  ) => Atom.Atom<EnvironmentConnectionPhase | null | undefined>;
  /** For a client that also keeps visits itself. */
  readonly lastVisitedAtAtom?: (ref: ScopedThreadRef) => Atom.Atom<string | null | undefined>;
}) {
  const entriesAtom = Atom.make(
    (get) =>
      new Map(
        get(input.environmentBotsAtom).map((entry) => [
          environmentBotKey(entry.environmentId, entry.bot.id),
          entry,
        ]),
      ),
  ).pipe(Atom.withLabel("bot-status:entries"));

  const entryAtom = Atom.family((key: string) =>
    Atom.make((get) => get(entriesAtom).get(key) ?? null).pipe(
      Atom.withLabel(`bot-status:entry:${key}`),
    ),
  );

  const machineAwayAtom = Atom.family((environmentId: EnvironmentId) =>
    Atom.make((get): boolean => {
      switch (get(input.connectionStateAtom(environmentId))) {
        case "connected":
        case "connecting":
        case null:
        case undefined:
          return false;
        case "reconnecting": {
          // oxlint-disable-next-line effecttsgo/global-timers -- An atom's own deadline, outside an Effect runtime.
          const timer = setTimeout(() => get.setSelf(true), MACHINE_AWAY_AFTER_MS);
          get.addFinalizer(() => clearTimeout(timer));
          return Option.getOrElse(get.self<boolean>(), () => false);
        }
        case "available":
        case "offline":
        case "error":
        case "unsupported":
          return true;
      }
    }).pipe(Atom.withLabel(`bot-status:machine-away:${environmentId}`)),
  );

  /** Each of a bot's sessions with how it is going, newest first. */
  const sessionStatesAtom = Atom.family((key: string) =>
    Atom.make((get): ReadonlyArray<BotSessionState> => {
      const entry = get(entryAtom(key));
      const next = (entry?.bot.sessions ?? []).map((session): BotSessionState => {
        // A session on a linked machine lives in that machine's environment.
        const ref = {
          environmentId: session.environmentId ?? entry!.environmentId,
          threadId: session.threadId,
        };
        const shell = get(input.threadShellAtom(ref));
        const status = shell === null ? null : botSessionStatus(shell);
        return {
          session,
          ref,
          title: shell?.title ?? session.title,
          status: status === "stopped" && shell?.latestRun?.status === "failed" ? "failed" : status,
          activity: status === "working" ? (session.activity ?? null) : null,
          runStartedAt: shell?.runtime?.activityStartedAt ?? shell?.latestRun?.startedAt ?? null,
          runEndedAt: shell?.latestRun?.completedAt ?? null,
        };
      });
      const previous = Option.getOrElse(
        get.self<ReadonlyArray<BotSessionState>>(),
        () => NO_SESSIONS,
      );
      return next.length === previous.length &&
        next.every((state, index) => sameSessionState(state, previous[index]))
        ? previous
        : next;
    }).pipe(Atom.withLabel(`bot-status:sessions:${key}`)),
  );

  const statusAtom = Atom.family((key: string) =>
    Atom.make((get): BotStatus => {
      const entry = get(entryAtom(key));
      if (entry === null) return BOT_READY;
      const threadRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
      const next = resolveBotStatus({
        bot: entry.bot,
        shell: get(input.threadShellAtom(threadRef)),
        threadRef,
        waitingSessions: get(sessionStatesAtom(key))
          .filter((state) => state.status === "needs-input")
          .map((state) => state.ref),
        machineAway: get(machineAwayAtom(entry.environmentId)),
      });
      const previous = Option.getOrNull(get.self<BotStatus>());
      return previous !== null && sameBotStatus(previous, next) ? previous : next;
    }).pipe(Atom.withLabel(`bot-status:${key}`)),
  );

  const sessionsNeedYouAtom = Atom.family((key: string) =>
    Atom.make((get) =>
      get(sessionStatesAtom(key)).some((state) => state.status === "needs-input"),
    ).pipe(Atom.withLabel(`bot-status:sessions-need-you:${key}`)),
  );

  /** When its own run or its earliest running watched session started, for `resolveBotPresence`. */
  const workingSinceAtom = Atom.family((key: string) =>
    Atom.make((get): number | null => {
      const entry = get(entryAtom(key));
      if (entry === null) return null;
      const watched = get(sessionStatesAtom(key)).filter((state) => state.session.watching);
      return botWorkingSinceMs(
        [
          { environmentId: entry.environmentId, threadId: entry.bot.threadId },
          ...watched.map((state) => state.ref),
        ].map((ref) => get(input.threadShellAtom(ref))),
      );
    }).pipe(Atom.withLabel(`bot-status:working-since:${key}`)),
  );

  const unreadAtom = Atom.family((key: string) =>
    Atom.make((get): number => {
      const entry = get(entryAtom(key));
      if (entry === null) return 0;
      const ref = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
      const shell = get(input.threadShellAtom(ref));
      // Without its thread there is no visit to count from.
      if (shell === null) return 0;
      return botUnreadCount({
        recentRuns: entry.bot.recentRuns,
        lastVisitedAt:
          input.lastVisitedAtAtom === undefined
            ? shell.lastVisitedAt
            : get(input.lastVisitedAtAtom(ref)),
        latestRun: shell.latestRun,
        threadUpdatedAt: shell.updatedAt,
      });
    }).pipe(Atom.withLabel(`bot-status:unread:${key}`)),
  );

  const keysAtom = Atom.make((get) =>
    keepSameKeys(get.self<ReadonlyArray<string>>(), [...get(entriesAtom).keys()]),
  ).pipe(Atom.withLabel("bot-status:keys"));

  /** For a folded Bots header: how many bots need the user, and all their unread messages. */
  const totalsAtom = Atom.make((get): { readonly needsYou: number; readonly unread: number } => {
    let needsYou = 0;
    let unread = 0;
    for (const key of get(keysAtom)) {
      if (get(statusAtom(key)).kind === "needs-you") needsYou += 1;
      unread += get(unreadAtom(key));
    }
    const previous = Option.getOrNull(
      get.self<{ readonly needsYou: number; readonly unread: number }>(),
    );
    return previous?.needsYou === needsYou && previous.unread === unread
      ? previous
      : { needsYou, unread };
  }).pipe(Atom.withLabel("bot-status:totals"));

  /** Needs the user, unread, working, then the rest in the usual order. See `holdBotOrder`. */
  const orderedKeysAtom = Atom.make((get): ReadonlyArray<string> => {
    const next = get(keysAtom)
      .map((key) => ({ key, rank: botOrderRank(get(statusAtom(key)), get(unreadAtom(key))) }))
      // `map` returned a new array; Hermes has no `toSorted`.
      .sort((left, right) => left.rank - right.rank)
      .map((entry) => entry.key);
    return keepSameKeys(get.self<ReadonlyArray<string>>(), next);
  }).pipe(Atom.withLabel("bot-status:ordered-keys"));

  return {
    statusAtom,
    sessionStatesAtom,
    sessionsNeedYouAtom,
    workingSinceAtom,
    unreadAtom,
    totalsAtom,
    orderedKeysAtom,
  };
}
