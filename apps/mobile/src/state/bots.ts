import { useAtomValue } from "@effect/atom-react";
import { createEnvironmentBotAtoms, type EnvironmentBot } from "@t3tools/client-runtime/state/bots";
import { createBotPetEnvironmentAtoms } from "@t3tools/client-runtime/state/botPets";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { ScopedThreadRef } from "@t3tools/contracts";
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
