import { useAtomValue } from "@effect/atom-react";
import { botShellIsReplying } from "@t3tools/client-runtime/bots";
import { enabledEnvironmentIds } from "@t3tools/client-runtime/state/connections";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { Bot, BotReaction, EnvironmentId, ScopedThreadRef } from "@t3tools/contracts";
import * as Option from "effect/Option";
import { AsyncResult, Atom } from "effect/reactivity";

import { environmentCatalog } from "../connection/catalog";
import { appAtomRegistry } from "../rpc/atomRegistry";
import { serverEnvironment } from "./server";
import { environmentThreadShells } from "./threads";

export interface EnvironmentBot {
  readonly environmentId: EnvironmentId;
  readonly bot: Bot;
}

const EMPTY_BOTS: ReadonlyArray<EnvironmentBot> = [];
const EMPTY_KEYS: ReadonlySet<string> = new Set();

let previousBots: ReadonlyArray<EnvironmentBot> = EMPTY_BOTS;
/** Bots from every connected environment whose Labs → Bots is on, oldest first. */
const environmentBotsAtom = Atom.make((get) => {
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

export function useEnvironmentBots(): ReadonlyArray<EnvironmentBot> {
  return useAtomValue(environmentBotsAtom);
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
export function useBotReaction(entry: EnvironmentBot): string | null {
  const reactions = useAtomValue(botReactionsAtom(entry.environmentId));
  return reactions.find((reaction) => reaction.botId === entry.bot.id)?.stateId ?? null;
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
