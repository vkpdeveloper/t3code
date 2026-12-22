import { useAtomValue } from "@effect/atom-react";
import { threadKey } from "@t3tools/client-runtime/state/entities";

import type { EnvironmentBot } from "../../state/bots.ts";
import { preferencesAtom, readPreferences, savePreferences } from "../../state/preferences.ts";
import { botThreadRef } from "./botPresence.ts";

/**
 * Whether a bot's thread shows its full timeline instead of its chat, remembered per thread. Off
 * by default; the chat is the bot.
 */
export function useBotShowWork(entry: EnvironmentBot | null): boolean {
  const key = entry === null ? null : threadKey(botThreadRef(entry));
  return useAtomValue(
    preferencesAtom,
    (preferences) => key !== null && preferences.botShowWorkThreads.includes(key),
  );
}

export function setBotShowWork(entry: EnvironmentBot, show: boolean): void {
  const key = threadKey(botThreadRef(entry));
  const others = readPreferences().botShowWorkThreads.filter((thread) => thread !== key);
  void savePreferences({ botShowWorkThreads: show ? [...others, key] : others });
}
