import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import * as Atom from "effect/reactivity/Atom";

import { m } from "../../i18n/messages.ts";
import { activeNavigationRouteAtom } from "../../navigation/rootNavigation.ts";
import { currentAppState } from "../../platform/deviceSignals.ts";
import { t3Platform } from "../../platform/native.ts";
import { environmentBotKey, environmentBots } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentThreadShells } from "../../state/threads.ts";
import {
  type BotAnnouncement,
  type BotNoticeMemory,
  observeBotForNotice,
} from "./botInAppNotices.logic.ts";

/** A bot speaking up while its chat is not on screen, for the in-app card. */
export interface BotInAppNotice extends BotAnnouncement {
  readonly id: string;
  readonly environmentId: EnvironmentId;
  readonly botThreadId: ThreadId;
  readonly name: string;
  readonly petId: string;
  /** Its reply counts from this moment; an older one is not news. */
  readonly sinceMs: number;
}

export const botInAppNoticeAtom = Atom.make<BotInAppNotice | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:bot-in-app-notice"),
);

// Quiet shells change with a run's state, not with every streamed token.
const botNoticeInputsAtom = Atom.make((get) =>
  get(environmentBots.environmentBotsAtom).map((entry) => ({
    entry,
    shell: get(
      environmentThreadShells.quietThreadShellAtom({
        environmentId: entry.environmentId,
        threadId: entry.bot.threadId,
      }),
    ),
  })),
).pipe(Atom.withLabel("nitro:bot-notice-inputs"));

// Joined, so a bot list that changed in any other way does not reach native code again.
const botThreadsAtom = Atom.make((get) =>
  get(environmentBots.environmentBotsAtom)
    .map(({ environmentId, bot }) => `${environmentId}/${bot.threadId}`)
    .join("\n"),
).pipe(Atom.withLabel("nitro:bot-threads"));

let noticeSequence = 0;

// A card the user is writing a reply in stays up; the newest notice meanwhile waits for it.
let heldNoticeId: string | null = null;
let waitingNotice: BotInAppNotice | null = null;

const isOnScreen = (environmentId: EnvironmentId, threadIds: ReadonlyArray<ThreadId>) => {
  const { threadRef } = appAtomRegistry.get(activeNavigationRouteAtom);
  return threadRef?.environmentId === environmentId && threadIds.includes(threadRef.threadId);
};

/** A card holds while its reply field is focused or has a draft. */
export function holdBotInAppNotice(id: string, held: boolean): void {
  if (held) heldNoticeId = id;
  else if (heldNoticeId === id) heldNoticeId = null;
}

/** Closes the card for `id`, then shows the notice that waited for it, unless its chat is open. */
export function closeBotInAppNotice(id: string): void {
  if (appAtomRegistry.get(botInAppNoticeAtom)?.id !== id) return;
  if (heldNoticeId === id) heldNoticeId = null;
  const next = waitingNotice;
  waitingNotice = null;
  const answered = next !== null && isOnScreen(next.environmentId, next.threadIds);
  appAtomRegistry.set(botInAppNoticeAtom, answered ? null : next);
}

const showBotInAppNotice = (notice: BotInAppNotice) => {
  const current = appAtomRegistry.get(botInAppNoticeAtom);
  if (current !== null && current.id === heldNoticeId) waitingNotice = notice;
  else appAtomRegistry.set(botInAppNoticeAtom, notice);
};

/** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
export function installBotInAppNotices(): () => void {
  const memories = new Map<string, BotNoticeMemory>();
  // The card replaces the system's banner while the app is open.
  const stopThreads = appAtomRegistry.subscribe(
    botThreadsAtom,
    (threads) => t3Platform().setForegroundBotThreads(threads === "" ? [] : threads.split("\n")),
    { immediate: true },
  );
  // Opening the chat or session another way answers the card too.
  const stopOnScreen = appAtomRegistry.subscribe(activeNavigationRouteAtom, () => {
    if (
      waitingNotice !== null &&
      isOnScreen(waitingNotice.environmentId, waitingNotice.threadIds)
    ) {
      waitingNotice = null;
    }
    const current = appAtomRegistry.get(botInAppNoticeAtom);
    if (current !== null && isOnScreen(current.environmentId, current.threadIds)) {
      closeBotInAppNotice(current.id);
    }
  });
  const stopBots = appAtomRegistry.subscribe(
    botNoticeInputsAtom,
    (inputs) => {
      const seen = new Set<string>();
      for (const { entry, shell } of inputs) {
        const { environmentId, bot } = entry;
        const key = environmentBotKey(environmentId, bot.id);
        seen.add(key);
        const { memory, announcement } = observeBotForNotice(
          memories.get(key),
          bot,
          shell,
          Date.now(),
          m,
        );
        memories.set(key, memory);
        if (announcement === null || currentAppState() !== "active") continue;
        if (isOnScreen(environmentId, announcement.threadIds)) continue;
        const requestedAt = Date.parse(shell?.latestRun?.requestedAt ?? "");
        showBotInAppNotice({
          ...announcement,
          id: `${key}:${(noticeSequence += 1)}`,
          environmentId,
          botThreadId: bot.threadId,
          name: bot.name,
          petId: bot.pet,
          sinceMs: Number.isNaN(requestedAt) ? 0 : requestedAt,
        });
      }
      for (const key of memories.keys()) if (!seen.has(key)) memories.delete(key);
    },
    { immediate: true },
  );
  return () => {
    stopThreads();
    t3Platform().setForegroundBotThreads([]);
    stopOnScreen();
    stopBots();
    waitingNotice = null;
  };
}
