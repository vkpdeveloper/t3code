import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  type Bot,
  type BotHiddenRunsResult,
  BotListResult,
  type BotLiveResult,
  type BotReaction,
} from "@t3tools/contracts/bot";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";

import { type BotHiddenRuns, botHiddenRuns, botHiddenRunsFrom } from "../bots.ts";
import { type EnvironmentCatalogState, enabledEnvironmentIds } from "./connections.ts";
import { parseThreadKey, threadKey } from "./entities.ts";
import { persistQuery } from "./queryPersistence.ts";
import { sameData } from "./sameData.ts";

export interface EnvironmentBot {
  readonly environmentId: EnvironmentId;
  readonly bot: Bot;
}

/** One bot across environments; ids are free-form, so the delimiter is one neither can hold. */
export const environmentBotKey = (environmentId: EnvironmentId, botId: Bot["id"]) =>
  `${environmentId}\u0000${botId}`;

const EMPTY_BOTS: ReadonlyArray<EnvironmentBot> = [];
const EMPTY_KEYS: ReadonlyArray<string> = [];
const EMPTY_KEY_SET: ReadonlySet<string> = new Set();
const EMPTY_REACTIONS: ReadonlyArray<BotReaction> = [];
const BOT_LIST_CACHE_KEY = "bots:list";
const botListPersistence = persistQuery(BotListResult);

type EnvironmentTarget = { readonly environmentId: EnvironmentId; readonly input: {} };
type ThreadTarget = {
  readonly environmentId: EnvironmentId;
  readonly input: { readonly threadId: Bot["threadId"] };
};

const NO_HIDDEN_RUNS: BotHiddenRuns = { whole: new Set(), prompts: new Set() };

/**
 * The bot with what it is doing this moment laid over it. Servers from before `bots.subscribeLive`
 * send none of it there, and keep sending it in the bot.
 */
export function withBotLive(bot: Bot, live: BotLiveResult | undefined): Bot {
  if (live === undefined) return bot;
  const now = live.bots.find((entry) => entry.botId === bot.id);
  const activityOf = (threadId: string) =>
    live.sessions.find((entry) => entry.threadId === threadId)?.activity;
  const sessions = bot.sessions?.some((session) => activityOf(session.threadId) !== undefined)
    ? bot.sessions.map((session) => {
        const activity = activityOf(session.threadId);
        return activity === undefined ? session : { ...session, activity };
      })
    : bot.sessions;
  if (now === undefined && sessions === bot.sessions) return bot;
  return {
    ...bot,
    ...(now?.calling === undefined ? {} : { calling: now.calling }),
    ...(now?.lastReply === undefined ? {} : { lastReply: now.lastReply }),
    ...(sessions === undefined ? {} : { sessions }),
  };
}

/**
 * Keeps each bot's entry while its data is the same, so a push that changes one bot re-renders
 * only views of that bot. Returns the previous array when no entry changed.
 */
export function createStableBotEntries() {
  const previousEntries = new Map<string, EnvironmentBot>();
  let previousBots: ReadonlyArray<EnvironmentBot> = EMPTY_BOTS;
  return (next: ReadonlyArray<EnvironmentBot>): ReadonlyArray<EnvironmentBot> => {
    const stable = next.map((entry) => {
      const held = previousEntries.get(environmentBotKey(entry.environmentId, entry.bot.id));
      return held !== undefined && sameData(held.bot, entry.bot) ? held : entry;
    });
    previousEntries.clear();
    for (const entry of stable) {
      previousEntries.set(environmentBotKey(entry.environmentId, entry.bot.id), entry);
    }
    if (
      stable.length === previousBots.length &&
      stable.every((entry, index) => entry === previousBots[index])
    ) {
      return previousBots;
    }
    previousBots = stable.length === 0 ? EMPTY_BOTS : stable;
    return previousBots;
  };
}

/**
 * Bots from every enabled environment whose Labs → Bots is on, with per-bot reads so one bot's
 * update re-renders only what shows that bot. The last list each environment sent is kept in the
 * offline query cache, so a client draws its bots before it connects.
 */
export function createEnvironmentBotAtoms<R, E>(
  runtime: Atom.AtomRuntime<R, E>,
  input: {
    readonly catalogValueAtom: Atom.Atom<EnvironmentCatalogState>;
    readonly botsEnabledAtom: (environmentId: EnvironmentId) => Atom.Atom<boolean>;
    readonly botsLive: (
      target: EnvironmentTarget,
    ) => Atom.Atom<AsyncResult.AsyncResult<BotListResult, unknown>>;
    readonly botReactions: (
      target: EnvironmentTarget,
    ) => Atom.Atom<AsyncResult.AsyncResult<ReadonlyArray<BotReaction>, unknown>>;
    readonly botLive: (
      target: EnvironmentTarget,
    ) => Atom.Atom<AsyncResult.AsyncResult<BotLiveResult, unknown>>;
    readonly botHiddenRuns: (
      target: ThreadTarget,
    ) => Atom.Atom<AsyncResult.AsyncResult<BotHiddenRunsResult, unknown>>;
  },
) {
  const cachedListAtom = Atom.family((environmentId: EnvironmentId) =>
    runtime
      .atom(botListPersistence.load(environmentId, BOT_LIST_CACHE_KEY))
      .pipe(Atom.keepAlive, Atom.withLabel(`environment-bots:cached:${environmentId}`)),
  );
  // Saves each list the server sends; mounted by the list below while the environment has bots on.
  // A reconnect resends the list it already saved, which is not written again.
  const cacheWriterAtom = Atom.family((environmentId: EnvironmentId) => {
    let saved: BotListResult | undefined;
    return runtime
      .atom((get) => {
        const live = AsyncResult.value(get(input.botsLive({ environmentId, input: {} })));
        if (Option.isNone(live)) return Effect.void;
        const previous =
          saved ??
          Option.getOrUndefined(
            Option.flatten(AsyncResult.value(get(cachedListAtom(environmentId)))),
          );
        if (previous !== undefined && sameData(previous, live.value)) return Effect.void;
        saved = live.value;
        return botListPersistence.save(environmentId, BOT_LIST_CACHE_KEY, live.value);
      })
      .pipe(Atom.withLabel(`environment-bots:cache-writer:${environmentId}`));
  });

  const stableEntries = createStableBotEntries();
  /** Oldest first. */
  const environmentBotsAtom = Atom.make((get) => {
    const next: Array<EnvironmentBot> = [];
    for (const environmentId of enabledEnvironmentIds(get(input.catalogValueAtom))) {
      // Off, or a server from before bots: no subscription at all.
      if (!get(input.botsEnabledAtom(environmentId))) continue;
      get(cacheWriterAtom(environmentId));
      const live = AsyncResult.value(get(input.botsLive({ environmentId, input: {} })));
      const listed = Option.isSome(live)
        ? live.value
        : Option.getOrUndefined(
            Option.flatten(AsyncResult.value(get(cachedListAtom(environmentId)))),
          );
      const now = Option.getOrUndefined(
        AsyncResult.value(get(input.botLive({ environmentId, input: {} }))),
      );
      for (const bot of listed?.bots ?? [])
        next.push({ environmentId, bot: withBotLive(bot, now) });
    }
    next.sort((left, right) => left.bot.createdAt.localeCompare(right.bot.createdAt));
    return stableEntries(next);
  }).pipe(Atom.withLabel("environment-bots"));

  let previousKeys: ReadonlyArray<string> = EMPTY_KEYS;
  /** Bot keys in list order; changes only when a bot comes, goes or moves. */
  const botKeysAtom = Atom.make((get) => {
    const next = get(environmentBotsAtom).map((entry) =>
      environmentBotKey(entry.environmentId, entry.bot.id),
    );
    if (
      next.length === previousKeys.length &&
      next.every((key, index) => key === previousKeys[index])
    ) {
      return previousKeys;
    }
    previousKeys = next.length === 0 ? EMPTY_KEYS : next;
    return previousKeys;
  }).pipe(Atom.withLabel("environment-bot-keys"));

  const botAtom = Atom.family((key: string) =>
    Atom.make(
      (get) =>
        get(environmentBotsAtom).find(
          (entry) => environmentBotKey(entry.environmentId, entry.bot.id) === key,
        ) ?? null,
    ).pipe(Atom.withLabel(`environment-bot:${key}`)),
  );

  let previousThreadKeys: ReadonlySet<string> = EMPTY_KEY_SET;
  /** Bot threads, which a Bots section lists in place of the normal thread lists. */
  const botThreadKeysAtom = Atom.make((get) => {
    const next = new Set(
      get(environmentBotsAtom).map(({ environmentId, bot }) =>
        threadKey({ environmentId, threadId: bot.threadId }),
      ),
    );
    if (
      next.size === previousThreadKeys.size &&
      [...next].every((key) => previousThreadKeys.has(key))
    ) {
      return previousThreadKeys;
    }
    previousThreadKeys = next.size === 0 ? EMPTY_KEY_SET : next;
    return previousThreadKeys;
  }).pipe(Atom.withLabel("environment-bot-thread-keys"));

  /** The bot that owns a thread, by the thread's `threadKey`. */
  const botForThreadAtom = Atom.family((key: string) =>
    Atom.make(
      (get) =>
        get(environmentBotsAtom).find(
          (entry) =>
            threadKey({ environmentId: entry.environmentId, threadId: entry.bot.threadId }) === key,
        ) ?? null,
    ).pipe(Atom.withLabel(`environment-bot-for-thread:${key}`)),
  );

  /** The bot whose chat was cleared away from a thread, by that thread's `threadKey`. */
  const botForFormerThreadAtom = Atom.family((key: string) =>
    Atom.make(
      (get) =>
        get(environmentBotsAtom).find(
          (entry) =>
            entry.bot.formerThreadId !== undefined &&
            threadKey({
              environmentId: entry.environmentId,
              threadId: entry.bot.formerThreadId,
            }) === key,
        ) ?? null,
    ).pipe(Atom.withLabel(`environment-bot-for-former-thread:${key}`)),
  );

  /**
   * Where a message goes whose chat the server dropped, by that chat's `threadKey`: the bot's new
   * chat after a clear, null when no bot has the thread, and "unknown" while the bots known here
   * can be from before the clear.
   */
  const chatAfterClearAtom = Atom.family((key: string) =>
    Atom.make((get): Bot["threadId"] | "unknown" | null => {
      const cleared = get(botForFormerThreadAtom(key));
      if (cleared !== null) return cleared.bot.threadId;
      const { environmentId } = parseThreadKey(key);
      if (!get(input.botsEnabledAtom(environmentId))) return null;
      const live = AsyncResult.value(get(input.botsLive({ environmentId, input: {} })));
      return Option.isSome(live) && get(botForThreadAtom(key)) === null ? null : "unknown";
    }).pipe(Atom.withLabel(`environment-bot-chat-after-clear:${key}`)),
  );

  /** The bot that started a thread, from the sessions its bot record lists, by `threadKey`. */
  const botSessionOwnerAtom = Atom.family((key: string) =>
    Atom.make(
      (get) =>
        get(environmentBotsAtom).find((entry) =>
          (entry.bot.sessions ?? []).some(
            (session) =>
              (session.startedByBot || session.watching) &&
              threadKey({ environmentId: entry.environmentId, threadId: session.threadId }) === key,
          ),
        ) ?? null,
    ).pipe(Atom.withLabel(`environment-bot-session-owner:${key}`)),
  );

  const environmentReactionsAtom = Atom.family((environmentId: EnvironmentId) =>
    Atom.make((get) =>
      get(input.botsEnabledAtom(environmentId))
        ? Option.getOrElse(
            AsyncResult.value(get(input.botReactions({ environmentId, input: {} }))),
            () => EMPTY_REACTIONS,
          )
        : EMPTY_REACTIONS,
    ).pipe(Atom.withLabel(`environment-bot-reactions:${environmentId}`)),
  );

  /** The state a bot is playing after `bot_react`, or null; the server clears it after a moment. */
  const botReactionAtom = Atom.family((key: string) =>
    Atom.make((get) => {
      const entry = get(botAtom(key));
      if (entry === null) return null;
      return (
        get(environmentReactionsAtom(entry.environmentId)).find(
          (reaction) => reaction.botId === entry.bot.id,
        )?.stateId ?? null
      );
    }).pipe(Atom.withLabel(`environment-bot-reaction:${key}`)),
  );

  /**
   * What a bot's chat leaves out, by its thread's `threadKey`; the same sets until they change.
   * Until the server answers, or from a server older than the stream, its recent runs say.
   */
  const botHiddenRunsAtom = Atom.family((key: string) => {
    const { environmentId, threadId } = parseThreadKey(key);
    return Atom.make((get) => {
      const result = get(input.botHiddenRuns({ environmentId, input: { threadId } }));
      if (AsyncResult.isSuccess(result)) return botHiddenRunsFrom(result.value);
      const entry = get(botForThreadAtom(key));
      return entry === null ? NO_HIDDEN_RUNS : botHiddenRuns(entry.bot);
    }).pipe(Atom.withLabel(`environment-bot-hidden-runs:${key}`));
  });

  return {
    environmentBotsAtom,
    botHiddenRunsAtom,
    botKeysAtom,
    botAtom,
    botThreadKeysAtom,
    botForThreadAtom,
    botForFormerThreadAtom,
    chatAfterClearAtom,
    botSessionOwnerAtom,
    botReactionAtom,
  };
}
