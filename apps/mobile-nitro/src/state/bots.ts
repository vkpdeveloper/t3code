import { useAtomValue } from "@effect/atom-react";
import type { BotHiddenRuns } from "@t3tools/client-runtime/bots";
import { createEnvironmentBotAtoms, type EnvironmentBot } from "@t3tools/client-runtime/state/bots";
import { createBotPetEnvironmentAtoms } from "@t3tools/client-runtime/state/botPets";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotSession } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";

import { connectionAtomRuntime } from "../connection/runtime.ts";
import { environmentCatalog } from "./environmentCatalog.ts";
import { serverEnvironment } from "./server.ts";

export type { EnvironmentBot };
export { environmentBotKey } from "@t3tools/client-runtime/state/bots";

export const environmentBots = createEnvironmentBotAtoms(connectionAtomRuntime, {
  catalogValueAtom: environmentCatalog.catalogValueAtom,
  botsEnabledAtom: serverEnvironment.botsEnabledAtom,
  botsLive: serverEnvironment.botsLive,
  botReactions: serverEnvironment.botReactions,
  botLive: serverEnvironment.botLive,
  botHiddenRuns: serverEnvironment.botHiddenRuns,
});

export const botPetEnvironment = createBotPetEnvironmentAtoms(connectionAtomRuntime);

const NO_BOT_ATOM = Atom.make<EnvironmentBot | null>(null);

export function useBotKeys(): ReadonlyArray<string> {
  return useAtomValue(environmentBots.botKeysAtom);
}

export function useEnvironmentBots(): ReadonlyArray<EnvironmentBot> {
  return useAtomValue(environmentBots.environmentBotsAtom);
}

export function useBot(key: string | null): EnvironmentBot | null {
  return useAtomValue(key === null ? NO_BOT_ATOM : environmentBots.botAtom(key));
}

export function useBotForThread(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(
    ref === null ? NO_BOT_ATOM : environmentBots.botForThreadAtom(threadKey(ref)),
  );
}

const NO_HIDDEN_RUNS_ATOM = Atom.make<BotHiddenRuns | null>(null);

/** What a bot's chat leaves out; null outside a bot's chat. */
export function useBotHiddenRuns(ref: ScopedThreadRef | null): BotHiddenRuns | null {
  return useAtomValue(
    ref === null ? NO_HIDDEN_RUNS_ATOM : environmentBots.botHiddenRunsAtom(threadKey(ref)),
  );
}

/** The bot whose chat was cleared away from this thread; its `threadId` is the new chat. */
export function useBotForFormerThread(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(
    ref === null ? NO_BOT_ATOM : environmentBots.botForFormerThreadAtom(threadKey(ref)),
  );
}

/** The bot that started this thread, for the mark on its row. */
export function useBotSessionOwner(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(
    ref === null ? NO_BOT_ATOM : environmentBots.botSessionOwnerAtom(threadKey(ref)),
  );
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

const botWatcherAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const ref = parseThreadKey(key);
    return (
      get(environmentBots.environmentBotsAtom).find(
        (entry) => botSessionAt(entry, ref)?.watching === true,
      ) ?? null
    );
  }),
);

/** The bot watching this thread, if any. */
export function useBotWatcher(ref: ScopedThreadRef | null): EnvironmentBot | null {
  return useAtomValue(ref === null ? NO_BOT_ATOM : botWatcherAtom(threadKey(ref)));
}

const canWatchWithBotAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const ref = parseThreadKey(key);
    const bots = get(environmentBots.environmentBotsAtom);
    // A bot on another machine watches it over that machine's link.
    if (bots.some((entry) => entry.bot.threadId === ref.threadId)) return false;
    return bots.some((entry) =>
      get(serverEnvironment.watchBotThread.permissionAtom(entry.environmentId)),
    );
  }),
);

/** Whether a bot can be handed this thread, which is not a bot's own. */
export function useCanWatchWithBot(ref: ScopedThreadRef | null): boolean {
  return useAtomValue(ref === null ? CANNOT_WATCH_ATOM : canWatchWithBotAtom(threadKey(ref)));
}
const CANNOT_WATCH_ATOM = Atom.make(false);
