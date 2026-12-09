import { useAtomValue } from "@effect/atom-react";
import { enabledEnvironmentIds } from "@t3tools/client-runtime/state/connections";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { Bot, EnvironmentId, ScopedThreadRef } from "@t3tools/contracts";
import * as Option from "effect/Option";
import { AsyncResult, Atom } from "effect/reactivity";

import { environmentCatalog } from "../connection/catalog";
import { appAtomRegistry } from "../rpc/atomRegistry";
import { serverEnvironment } from "./server";

export interface EnvironmentBot {
  readonly environmentId: EnvironmentId;
  readonly bot: Bot;
}

const EMPTY_BOTS: ReadonlyArray<EnvironmentBot> = [];
const EMPTY_KEYS: ReadonlySet<string> = new Set();

let previousBots: ReadonlyArray<EnvironmentBot> = EMPTY_BOTS;
/** Bots from every connected environment whose Labs → Bots is on, oldest first. */
export const environmentBotsAtom = Atom.make((get) => {
  const next: Array<EnvironmentBot> = [];
  for (const environmentId of enabledEnvironmentIds(get(environmentCatalog.catalogValueAtom))) {
    // Off, or a server from before bots: no subscription at all.
    if (!get(serverEnvironment.botsEnabledAtom(environmentId))) continue;
    const listed = Option.getOrUndefined(
      AsyncResult.value(get(serverEnvironment.botsLive({ environmentId, input: {} }))),
    );
    for (const bot of listed?.bots ?? []) next.push({ environmentId, bot });
  }
  next.sort((left, right) => left.bot.createdAt.localeCompare(right.bot.createdAt));
  if (
    next.length === previousBots.length &&
    next.every(
      (entry, index) =>
        entry.bot === previousBots[index]?.bot &&
        entry.environmentId === previousBots[index]?.environmentId,
    )
  ) {
    return previousBots;
  }
  previousBots = next.length === 0 ? EMPTY_BOTS : next;
  return previousBots;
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

export const botsEnabledAnywhereAtom = Atom.make((get) => {
  for (const environmentId of enabledEnvironmentIds(get(environmentCatalog.catalogValueAtom))) {
    if (get(serverEnvironment.botsEnabledAtom(environmentId))) return true;
  }
  return false;
}).pipe(Atom.withLabel("web-bots-enabled-anywhere"));

export function useEnvironmentBots(): ReadonlyArray<EnvironmentBot> {
  return useAtomValue(environmentBotsAtom);
}

export function useBotsEnabledAnywhere(): boolean {
  return useAtomValue(botsEnabledAnywhereAtom);
}

export function useBotForThread(ref: ScopedThreadRef | null): EnvironmentBot | null {
  const bots = useEnvironmentBots();
  if (ref === null) return null;
  return (
    bots.find(
      (entry) => entry.environmentId === ref.environmentId && entry.bot.threadId === ref.threadId,
    ) ?? null
  );
}

export type BotDialog =
  | { readonly kind: "create" }
  | { readonly kind: "settings"; readonly environmentId: EnvironmentId; readonly botId: Bot["id"] };

/** The open bot dialog. The sidebar, the bot header and the command palette all open it. */
export const botDialogAtom = Atom.make<BotDialog | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-dialog"),
);

export function openBotDialog(dialog: BotDialog | null): void {
  appAtomRegistry.set(botDialogAtom, dialog);
}

/** Whether the bot side panel is open in bot threads. */
export const botPanelOpenAtom = Atom.make(false).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-panel-open"),
);
