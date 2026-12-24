import { useAtomValue } from "@effect/atom-react";
import {
  type BotHiddenRuns,
  botHiddenRuns,
  botHiddenRunsFrom,
  type BotPetEvent,
  botPetEvents,
  botShellIsReplying,
} from "@t3tools/client-runtime/bots";
import type { BotStatus } from "@t3tools/client-runtime/bot-status";
import {
  type BotSessionState,
  createBotStatusAtoms,
} from "@t3tools/client-runtime/state/bot-status";
import { createBotPetMoments } from "@t3tools/client-runtime/state/botPetMoments";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import { enabledEnvironmentIds } from "@t3tools/client-runtime/state/connections";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotReaction, BotSession } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import { environmentCatalog } from "../connection/catalog";
import { appAtomRegistry } from "../rpc/atomRegistry";
import { type EnvironmentBot, environmentBotsAtom } from "./botEntries";
import { environmentPresentations } from "./presentation";
import { serverEnvironment } from "./server";
import { environmentThreadShells } from "./threads";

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

export const botStatuses = createBotStatusAtoms({
  environmentBotsAtom,
  threadShellAtom: environmentThreadShells.quietThreadShellAtom,
  connectionStateAtom: environmentPresentations.connectionPhaseAtom,
});

export const botEntryKey = (entry: EnvironmentBot) =>
  environmentBotKey(entry.environmentId, entry.bot.id);

export function useBotStatus(entry: EnvironmentBot): BotStatus {
  return useAtomValue(botStatuses.statusAtom(botEntryKey(entry)));
}

/** Every machine with bots on has sent its list, so an empty one means there are none. */
export const botsListedAtom = Atom.make((get) =>
  [...enabledEnvironmentIds(get(environmentCatalog.catalogValueAtom))].every(
    (environmentId) =>
      !get(serverEnvironment.botsEnabledAtom(environmentId)) ||
      Option.isSome(
        AsyncResult.value(get(serverEnvironment.botsLive({ environmentId, input: {} }))),
      ),
  ),
).pipe(Atom.withLabel("web-bots-listed"));

const NO_SESSION_STATES_ATOM = Atom.make((): ReadonlyArray<BotSessionState> => []).pipe(
  Atom.withLabel("web-no-bot-session-states"),
);

export function useBotSessionStates(entry: EnvironmentBot): ReadonlyArray<BotSessionState> {
  return useAtomValue(botStatuses.sessionStatesAtom(botEntryKey(entry)));
}

/** Null ids, outside a bot's chat, read none. */
export function useBotSessionStatesOf(
  environmentId: EnvironmentId | null,
  botId: Bot["id"] | null,
): ReadonlyArray<BotSessionState> {
  return useAtomValue(
    environmentId === null || botId === null
      ? NO_SESSION_STATES_ATOM
      : botStatuses.sessionStatesAtom(environmentBotKey(environmentId, botId)),
  );
}

// Its server has Undo for an answered card, a second try for a bot's own run, and quiet hours.
const botCareAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make(
    (get) =>
      get(serverEnvironment.configValueAtom(environmentId))?.environment.capabilities.botCare ===
      true,
  ).pipe(Atom.withLabel(`web-bot-care:${environmentId}`)),
);
const canUndoBotOkAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make(
    (get) =>
      get(botCareAtom(environmentId)) &&
      get(serverEnvironment.undoBotOk.permissionAtom(environmentId)),
  ).pipe(Atom.withLabel(`web-can-undo-bot-ok:${environmentId}`)),
);
const canRetryBotRunAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make(
    (get) =>
      get(botCareAtom(environmentId)) &&
      get(serverEnvironment.retryBotRun.permissionAtom(environmentId)),
  ).pipe(Atom.withLabel(`web-can-retry-bot-run:${environmentId}`)),
);
const NO_ATOM = Atom.make(false).pipe(Atom.withLabel("web-bot-control:no"));

export function useBotCare(environmentId: EnvironmentId): boolean {
  return useAtomValue(botCareAtom(environmentId));
}

export function useCanUndoBotOk(environmentId: EnvironmentId): boolean {
  return useAtomValue(canUndoBotOkAtom(environmentId));
}

export function useCanRetryBotRun(environmentId: EnvironmentId | null): boolean {
  return useAtomValue(environmentId === null ? NO_ATOM : canRetryBotRunAtom(environmentId));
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

export function useBotWorkingSinceMs(entry: EnvironmentBot): number | null {
  return useAtomValue(botStatuses.workingSinceAtom(botEntryKey(entry)));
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
