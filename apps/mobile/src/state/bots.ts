import { useAtomValue } from "@effect/atom-react";
import { createEnvironmentBotAtoms, type EnvironmentBot } from "@t3tools/client-runtime/state/bots";
import { createBotPetEnvironmentAtoms } from "@t3tools/client-runtime/state/botPets";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { BotSession, ScopedThreadRef, ThreadId } from "@t3tools/contracts";
import { Atom } from "effect/reactivity";

import { environmentCatalog } from "../connection/catalog";
import { connectionAtomRuntime } from "../connection/runtime";
import { serverEnvironment } from "./server";

export type { EnvironmentBot };
export { environmentBotKey } from "@t3tools/client-runtime/state/bots";

export const environmentBots = createEnvironmentBotAtoms(connectionAtomRuntime, {
  catalogValueAtom: environmentCatalog.catalogValueAtom,
  botsEnabledAtom: serverEnvironment.botsEnabledAtom,
  botsLive: serverEnvironment.botsLive,
  botReactions: serverEnvironment.botReactions,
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

const botWatcherAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const ref = parseThreadKey(key);
    return (
      get(environmentBots.environmentBotsAtom).find(
        (entry) =>
          entry.environmentId === ref.environmentId &&
          botSessionFor(entry, ref.threadId)?.watching === true,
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
    if (!get(serverEnvironment.watchBotThread.permissionAtom(ref.environmentId))) return false;
    const local = get(environmentBots.environmentBotsAtom).filter(
      (entry) => entry.environmentId === ref.environmentId,
    );
    return local.length > 0 && local.every((entry) => entry.bot.threadId !== ref.threadId);
  }),
);

/** Whether a bot on the thread's machine can be handed this thread, which is not a bot's own. */
export function useCanWatchWithBot(ref: ScopedThreadRef | null): boolean {
  return useAtomValue(ref === null ? CANNOT_WATCH_ATOM : canWatchWithBotAtom(threadKey(ref)));
}
const CANNOT_WATCH_ATOM = Atom.make(false);
