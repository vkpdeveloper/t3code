import { createStableBotEntries, withBotLive } from "@t3tools/client-runtime/state/bots";
import { enabledEnvironmentIds } from "@t3tools/client-runtime/state/connections";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import { environmentCatalog } from "../connection/catalog";
import { serverEnvironment } from "./server";

// Apart from `bots.ts`, which reads `threads.ts`, because `threads.ts` reads these keys.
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
