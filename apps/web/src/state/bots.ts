import { useAtomValue } from "@effect/atom-react";
import {
  type BotHiddenRuns,
  botHiddenRuns,
  botHiddenRunsFrom,
  type BotPetEvent,
  botPetEvents,
  botSessionStatus,
  botShellIsReplying,
  botWorkingSinceMs,
} from "@t3tools/client-runtime/bots";
import { createBotPetMoments } from "@t3tools/client-runtime/state/botPetMoments";
import { createStableBotEntries, withBotLive } from "@t3tools/client-runtime/state/bots";
import { enabledEnvironmentIds } from "@t3tools/client-runtime/state/connections";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotReaction, BotSession, BotSessionActivity } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import { environmentCatalog } from "../connection/catalog";
import { appAtomRegistry } from "../rpc/atomRegistry";
import { serverEnvironment } from "./server";
import { environmentThreadShells } from "./threads";

export interface EnvironmentBot {
  readonly environmentId: EnvironmentId;
  readonly bot: Bot;
}

const EMPTY_KEYS: ReadonlySet<string> = new Set();

const stableEntries = createStableBotEntries();
/** Bots from every connected environment whose Labs → Bots is on, oldest first. */
export const environmentBotsAtom = Atom.make((get) => {
  const next: Array<EnvironmentBot> = [];
  for (const environmentId of enabledEnvironmentIds(get(environmentCatalog.catalogValueAtom))) {
    // Off, or a server from before bots: no subscription at all.
    if (!get(serverEnvironment.botsEnabledAtom(environmentId))) continue;
    const listed = Option.getOrUndefined(
      AsyncResult.value(get(serverEnvironment.botsLive({ environmentId, input: {} }))),
    );
    const now = Option.getOrUndefined(
      AsyncResult.value(get(serverEnvironment.botLive({ environmentId, input: {} }))),
    );
    for (const bot of listed?.bots ?? []) next.push({ environmentId, bot: withBotLive(bot, now) });
  }
  next.sort((left, right) => left.bot.createdAt.localeCompare(right.bot.createdAt));
  return stableEntries(next);
}).pipe(Atom.withLabel("web-environment-bots"));

let previousKeys: ReadonlySet<string> = EMPTY_KEYS;
/** Bot threads, which the Bots section lists in place of the No project list. */
export const botThreadKeysAtom = Atom.make((get) => {
  const bots = get(environmentBotsAtom);
  const next = new Set(
    bots.map(({ environmentId, bot }) => threadKey({ environmentId, threadId: bot.threadId })),
  );
  if (next.size === previousKeys.size && [...next].every((key) => previousKeys.has(key))) {
    return previousKeys;
  }
  previousKeys = next.size === 0 ? EMPTY_KEYS : next;
  return previousKeys;
}).pipe(Atom.withLabel("web-bot-thread-keys"));

export function useEnvironmentBots(): ReadonlyArray<EnvironmentBot> {
  return useAtomValue(environmentBotsAtom);
}

// One atom per thread, so a row re-renders only when the bot that owns its thread changes.
const botForThreadAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const ref = parseThreadKey(key);
    return (
      get(environmentBotsAtom).find(
        (entry) => entry.environmentId === ref.environmentId && entry.bot.threadId === ref.threadId,
      ) ?? null
    );
  }).pipe(Atom.withLabel(`web-bot-for-thread:${key}`)),
);

export function useBotForThread(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(ref === null ? NO_BOT_ATOM : botForThreadAtom(threadKey(ref)));
}

const NO_HIDDEN_RUNS: BotHiddenRuns = { whole: new Set(), prompts: new Set() };
// The same sets until the server sends a change, so the chat's rows are not derived again.
const botHiddenRunsAtom = Atom.family((key: string) => {
  const { environmentId, threadId } = parseThreadKey(key);
  return Atom.make((get) => {
    const result = get(serverEnvironment.botHiddenRuns({ environmentId, input: { threadId } }));
    if (AsyncResult.isSuccess(result)) return botHiddenRunsFrom(result.value);
    // Until the server answers, or from a server older than the stream, its recent runs say.
    const entry = get(botForThreadAtom(key));
    return entry === null ? NO_HIDDEN_RUNS : botHiddenRuns(entry.bot);
  }).pipe(Atom.withLabel(`web-bot-hidden-runs:${key}`));
});
const NO_HIDDEN_RUNS_ATOM = Atom.make<BotHiddenRuns | null>(null).pipe(
  Atom.withLabel("web-no-bot-hidden-runs"),
);

/** What a bot's chat leaves out; null ref, outside a bot's chat, reads null. */
export function useBotHiddenRuns(ref: ScopedThreadRef | null): BotHiddenRuns | null {
  return useAtomValue(ref === null ? NO_HIDDEN_RUNS_ATOM : botHiddenRunsAtom(threadKey(ref)));
}

const NO_BOT_ATOM = Atom.make<EnvironmentBot | null>(null).pipe(Atom.withLabel("web-no-bot"));

const clearedThreadSuccessorAtom = Atom.family((key: string) =>
  Atom.make((get): ScopedThreadRef | null => {
    const ref = parseThreadKey(key);
    const entry = get(environmentBotsAtom).find(
      ({ environmentId, bot }) =>
        environmentId === ref.environmentId && bot.formerThreadId === ref.threadId,
    );
    return entry === undefined
      ? null
      : { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  }).pipe(Atom.withLabel(`web-bot-cleared-thread:${key}`)),
);
const NO_SUCCESSOR_ATOM = Atom.make((): ScopedThreadRef | null => null);

/** The new chat of a bot whose chat was cleared away from this thread, so a view on it can follow. */
export function useClearedThreadSuccessor(ref: ScopedThreadRef | null): ScopedThreadRef | null {
  return useAtomValue(
    ref === null ? NO_SUCCESSOR_ATOM : clearedThreadSuccessorAtom(threadKey(ref)),
  );
}

const EMPTY_REACTIONS: ReadonlyArray<BotReaction> = [];
const botReactionsAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make((get) =>
    get(serverEnvironment.botsEnabledAtom(environmentId))
      ? Option.getOrElse(
          AsyncResult.value(get(serverEnvironment.botReactions({ environmentId, input: {} }))),
          () => EMPTY_REACTIONS,
        )
      : EMPTY_REACTIONS,
  ).pipe(Atom.withLabel(`web-bot-reactions:${environmentId}`)),
);

/** The state a bot is playing after `bot_react`, or null; the server clears it after a moment. */
export function useBotReaction(environmentId: EnvironmentId, botId: Bot["id"]): string | null {
  const reactions = useAtomValue(botReactionsAtom(environmentId));
  return reactions.find((reaction) => reaction.botId === botId)?.stateId ?? null;
}

// Reads the live shell, but changes only when replying starts or stops, so a row does not
// re-render on every streamed token.
const botReplyingAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const shell = get(environmentThreadShells.threadShellAtom(parseThreadKey(key)));
    return shell !== null && botShellIsReplying(shell.source);
  }).pipe(Atom.withLabel(`web-bot-replying:${key}`)),
);

export function useBotReplying(ref: ScopedThreadRef): boolean {
  return useAtomValue(botReplyingAtom(threadKey(ref)));
}

export function botSessionFor(entry: EnvironmentBot, threadId: ThreadId): BotSession | null {
  return (entry.bot.sessions ?? []).find((session) => session.threadId === threadId) ?? null;
}

/** The bot's session for a thread, which may be on a machine linked to the bot's. */
export function botSessionAt(entry: EnvironmentBot, ref: ScopedThreadRef): BotSession | null {
  return (
    (entry.bot.sessions ?? []).find(
      (session) =>
        session.threadId === ref.threadId &&
        (session.environmentId ?? entry.environmentId) === ref.environmentId,
    ) ?? null
  );
}

/** A bot's tag belongs on a thread it started or watches, not one it only watched once. */
const ownsThread = (session: BotSession | null) =>
  session !== null && (session.startedByBot || session.watching);

// One atom per thread row, so a row re-renders only when its own owner changes.
const botSessionOwnerAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const ref = parseThreadKey(key);
    const owners = get(environmentBotsAtom).filter((entry) => ownsThread(botSessionAt(entry, ref)));
    return owners.find((entry) => botSessionAt(entry, ref)?.watching === true) ?? owners[0] ?? null;
  }).pipe(Atom.withLabel(`web-bot-session-owner:${key}`)),
);

/**
 * The bot that started or watches this thread, from the sessions its bot record lists. A bot
 * watching it wins, so its tag can always stop the watch.
 */
export function useBotSessionOwner(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(ref === null ? NO_BOT_ATOM : botSessionOwnerAtom(threadKey(ref)));
}

// True while a session the bot started waits on an approval or a question from the user.
const botSessionsNeedYouAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    return (entry?.bot.sessions ?? []).some((session) => {
      const shell = get(
        environmentThreadShells.quietThreadShellAtom({
          environmentId: entry!.environmentId,
          threadId: session.threadId,
        }),
      );
      return shell !== null && (shell.hasPendingApprovals || shell.hasPendingUserInput);
    });
  }).pipe(Atom.withLabel(`web-bot-sessions-need-you:${key}`)),
);

export function useBotSessionsNeedYou(entry: EnvironmentBot): boolean {
  return useAtomValue(botSessionsNeedYouAtom(`${entry.environmentId}:${entry.bot.id}`));
}

export interface BotSessionState {
  readonly session: BotSession;
  readonly ref: ScopedThreadRef;
  readonly title: string;
  /** Null before it has run, or while this client does not have its thread. */
  readonly status: "needs-input" | "working" | "done" | "failed" | "stopped" | null;
  /** What its run does now, while it works; null where the server does not say. */
  readonly activity: BotSessionActivity | null;
  /** When its current or latest run started. */
  readonly runStartedAt: string | null;
}

const EMPTY_SESSION_STATES: ReadonlyArray<BotSessionState> = [];

// Each session with how it is going, newest first; a new array only when a row changes.
const botSessionStatesAtom = Atom.family((key: string) => {
  let previous = EMPTY_SESSION_STATES;
  return Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    const next = (entry?.bot.sessions ?? []).map((session): BotSessionState => {
      // A session on a linked machine lives in that machine's environment.
      const ref = {
        environmentId: session.environmentId ?? entry!.environmentId,
        threadId: session.threadId,
      };
      const shell = get(environmentThreadShells.quietThreadShellAtom(ref));
      const status = shell === null ? null : botSessionStatus(shell);
      return {
        session,
        ref,
        title: shell?.title ?? session.title,
        status: status === "stopped" && shell?.latestRun?.status === "failed" ? "failed" : status,
        activity: status === "working" ? (session.activity ?? null) : null,
        runStartedAt: shell?.runtime?.activityStartedAt ?? shell?.latestRun?.startedAt ?? null,
      };
    });
    if (
      next.length !== previous.length ||
      next.some(
        (state, index) =>
          state.session !== previous[index]?.session ||
          state.status !== previous[index]?.status ||
          state.title !== previous[index]?.title ||
          state.runStartedAt !== previous[index]?.runStartedAt,
      )
    ) {
      previous = next.length === 0 ? EMPTY_SESSION_STATES : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`web-bot-session-states:${key}`));
});

export function useBotSessionStates(entry: EnvironmentBot): ReadonlyArray<BotSessionState> {
  return useAtomValue(botSessionStatesAtom(`${entry.environmentId}:${entry.bot.id}`));
}

export function useBotSessionStatesOf(
  environmentId: EnvironmentId,
  botId: Bot["id"],
): ReadonlyArray<BotSessionState> {
  return useAtomValue(botSessionStatesAtom(`${environmentId}:${botId}`));
}

export interface BotSessionStart {
  readonly ref: ScopedThreadRef;
  readonly startedAt: string;
}

const EMPTY_SESSION_STARTS: ReadonlyArray<BotSessionStart> = [];

// Where its sessions sit in its chat; a new array only when one is added or dropped, not as they work.
// Sessions from before its chat began (a cleared chat) have no message to sit under.
const botSessionStartsAtom = Atom.family((key: string) => {
  let previous = EMPTY_SESSION_STARTS;
  return Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    const chatStartedAt =
      entry === undefined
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
          threadKey(start.ref) !== threadKey(previous[index]!.ref) ||
          start.startedAt !== previous[index]!.startedAt,
      )
    ) {
      previous = next.length === 0 ? EMPTY_SESSION_STARTS : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`web-bot-session-starts:${key}`));
});

const NO_SESSION_STARTS_ATOM = Atom.make(EMPTY_SESSION_STARTS).pipe(
  Atom.withLabel("web-no-bot-session-starts"),
);

/** Null ids, outside a bot's chat, read none. */
export function useBotSessionStarts(
  environmentId: EnvironmentId | null,
  botId: Bot["id"] | null,
): ReadonlyArray<BotSessionStart> {
  return useAtomValue(
    environmentId === null || botId === null
      ? NO_SESSION_STARTS_ATOM
      : botSessionStartsAtom(`${environmentId}:${botId}`),
  );
}

// When the bot's run or its earliest still-running watched session started; null when none runs.
const botWorkingSinceAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    if (entry === undefined) return null;
    const threadIds = [
      entry.bot.threadId,
      ...(entry.bot.sessions ?? []).filter((session) => session.watching).map((s) => s.threadId),
    ];
    return botWorkingSinceMs(
      threadIds.map((threadId) =>
        get(
          environmentThreadShells.quietThreadShellAtom({
            environmentId: entry.environmentId,
            threadId,
          }),
        ),
      ),
    );
  }).pipe(Atom.withLabel(`web-bot-working-since:${key}`)),
);

export function useBotWorkingSinceMs(entry: EnvironmentBot): number | null {
  return useAtomValue(botWorkingSinceAtom(`${entry.environmentId}:${entry.bot.id}`));
}

const EMPTY_PET_EVENTS: ReadonlyArray<BotPetEvent> = [];

// What the bot's pet can react to; a new array only when an event changes.
const botPetEventsAtom = Atom.family((key: string) => {
  let previous = EMPTY_PET_EVENTS;
  return Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    if (entry === undefined) return EMPTY_PET_EVENTS;
    const sessionShells = new Map(
      (entry.bot.sessions ?? []).map((session) => [
        session.threadId,
        get(
          environmentThreadShells.quietThreadShellAtom({
            environmentId: session.environmentId ?? entry.environmentId,
            threadId: session.threadId,
          }),
        ),
      ]),
    );
    const shell = get(
      environmentThreadShells.quietThreadShellAtom({
        environmentId: entry.environmentId,
        threadId: entry.bot.threadId,
      }),
    );
    const next = botPetEvents({ bot: entry.bot, shell, sessionShells });
    if (
      next.length !== previous.length ||
      next.some(
        (event, index) => event.id !== previous[index]?.id || event.atMs !== previous[index]?.atMs,
      )
    ) {
      previous = next.length === 0 ? EMPTY_PET_EVENTS : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`web-bot-pet-events:${key}`));
});

// Reading localStorage throws where the browser blocks storage; the pets then just forget.
function petMomentStorage(): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export const botPetMoments = createBotPetMoments(petMomentStorage());

export function useBotPetEvents(entry: EnvironmentBot): ReadonlyArray<BotPetEvent> {
  return useAtomValue(botPetEventsAtom(`${entry.environmentId}:${entry.bot.id}`));
}

export type BotDialog =
  | { readonly kind: "create" }
  | { readonly kind: "settings"; readonly environmentId: EnvironmentId; readonly botId: Bot["id"] }
  /** Hands a thread to a bot; with `botId`, edits the goal of that bot's watch. */
  | { readonly kind: "watch"; readonly threadRef: ScopedThreadRef; readonly botId?: Bot["id"] };

/** The open bot dialog. The sidebar, the bot header and the command palette all open it. */
export const botDialogAtom = Atom.make<BotDialog | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-dialog"),
);

export function openBotDialog(dialog: BotDialog | null): void {
  appAtomRegistry.set(botDialogAtom, dialog);
}

/**
 * Whether a bot can be handed this thread, which is not a bot's own. A bot on another machine
 * watches it over that machine's link.
 */
export function readCanWatchWithBot(ref: ScopedThreadRef): boolean {
  const bots = appAtomRegistry.get(environmentBotsAtom);
  if (bots.some((entry) => entry.bot.threadId === ref.threadId)) return false;
  return bots.some((entry) =>
    appAtomRegistry.get(serverEnvironment.watchBotThread.permissionAtom(entry.environmentId)),
  );
}
