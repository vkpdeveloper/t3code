import { type Bot, BotListResult, type BotReaction, type EnvironmentId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import { AsyncResult, Atom } from "effect/reactivity";

import { type EnvironmentCatalogState, enabledEnvironmentIds } from "./connections.ts";
import { threadKey } from "./entities.ts";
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
  },
) {
  const cachedListAtom = Atom.family((environmentId: EnvironmentId) =>
    runtime
      .atom(botListPersistence.load(environmentId, BOT_LIST_CACHE_KEY))
      .pipe(Atom.keepAlive, Atom.withLabel(`environment-bots:cached:${environmentId}`)),
  );
  // Saves each list the server sends; mounted by the list below while the environment has bots on.
  const cacheWriterAtom = Atom.family((environmentId: EnvironmentId) =>
    runtime
      .atom((get) => {
        const live = AsyncResult.value(get(input.botsLive({ environmentId, input: {} })));
        return Option.isSome(live)
          ? botListPersistence.save(environmentId, BOT_LIST_CACHE_KEY, live.value)
          : Effect.void;
      })
      .pipe(Atom.withLabel(`environment-bots:cache-writer:${environmentId}`)),
  );

  // Entries are kept by key so an unchanged bot keeps its object across list pushes.
  const previousEntries = new Map<string, EnvironmentBot>();
  let previousBots: ReadonlyArray<EnvironmentBot> = EMPTY_BOTS;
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
      for (const bot of listed?.bots ?? []) {
        const key = environmentBotKey(environmentId, bot.id);
        const held = previousEntries.get(key);
        next.push(held !== undefined && sameData(held.bot, bot) ? held : { environmentId, bot });
      }
    }
    next.sort((left, right) => left.bot.createdAt.localeCompare(right.bot.createdAt));
    previousEntries.clear();
    for (const entry of next) {
      previousEntries.set(environmentBotKey(entry.environmentId, entry.bot.id), entry);
    }
    if (
      next.length === previousBots.length &&
      next.every((entry, index) => entry === previousBots[index])
    ) {
      return previousBots;
    }
    previousBots = next.length === 0 ? EMPTY_BOTS : next;
    return previousBots;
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

  return {
    environmentBotsAtom,
    botKeysAtom,
    botAtom,
    botThreadKeysAtom,
    botForThreadAtom,
    botForFormerThreadAtom,
    botSessionOwnerAtom,
    botReactionAtom,
  };
}
