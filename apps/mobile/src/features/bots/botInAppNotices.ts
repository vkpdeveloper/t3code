import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import * as Atom from "effect/reactivity/Atom";
import { getMessages } from "gt-react-native";

import { isAppActive } from "../../lib/appState";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBotKey, environmentBots } from "../../state/bots";
import { environmentThreadShells } from "../../state/threads";
import {
  subscribeThreadDeepLinkOnScreen,
  threadDeepLinkOnScreenNow,
} from "../agent-awareness/notificationNavigation";
import { threadDeepLink } from "../agent-awareness/notificationPayload";
import {
  type BotAnnouncement,
  type BotNoticeMemory,
  observeBotForNotice,
} from "./botInAppNotices.logic";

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
  Atom.withLabel("mobile-bot-in-app-notice"),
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
).pipe(Atom.withLabel("mobile-bot-notice-inputs"));

let noticeSequence = 0;

// A card the user is writing a reply in stays up; the newest notice meanwhile waits for it.
let heldNoticeId: string | null = null;
let waitingNotice: BotInAppNotice | null = null;

const isOnScreen = (
  onScreen: string | null,
  environmentId: EnvironmentId,
  threadIds: ReadonlyArray<ThreadId>,
) => threadIds.some((threadId) => onScreen === threadDeepLink(environmentId, threadId));

/** A bot's own chat, whose alerts its in-app card shows while the app is open. */
export const botThreadDeepLinks = (): ReadonlySet<string> =>
  new Set(
    appAtomRegistry
      .get(environmentBots.environmentBotsAtom)
      .map(({ environmentId, bot }) => threadDeepLink(environmentId, bot.threadId)),
  );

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
  const answered =
    next !== null && isOnScreen(threadDeepLinkOnScreenNow(), next.environmentId, next.threadIds);
  appAtomRegistry.set(botInAppNoticeAtom, answered ? null : next);
}

const showBotInAppNotice = (notice: BotInAppNotice) => {
  if (appAtomRegistry.get(botInAppNoticeAtom)?.id === heldNoticeId) waitingNotice = notice;
  else appAtomRegistry.set(botInAppNoticeAtom, notice);
};

/** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
export function installBotInAppNotices(): () => void {
  const memories = new Map<string, BotNoticeMemory>();
  let stopped = false;
  // Opening the chat or session another way answers the card too.
  const stopOnScreen = subscribeThreadDeepLinkOnScreen((onScreen) => {
    if (
      waitingNotice !== null &&
      isOnScreen(onScreen, waitingNotice.environmentId, waitingNotice.threadIds)
    ) {
      waitingNotice = null;
    }
    const current = appAtomRegistry.get(botInAppNoticeAtom);
    if (current !== null && isOnScreen(onScreen, current.environmentId, current.threadIds)) {
      closeBotInAppNotice(current.id);
    }
  });
  const stopBots = appAtomRegistry.subscribe(
    botNoticeInputsAtom,
    (inputs) =>
      void getMessages().then((m) => {
        if (stopped) return;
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
          if (announcement === null || !isAppActive()) continue;
          if (isOnScreen(threadDeepLinkOnScreenNow(), environmentId, announcement.threadIds)) {
            continue;
          }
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
      }),
    { immediate: true },
  );
  return () => {
    stopped = true;
    stopOnScreen();
    stopBots();
    waitingNotice = null;
  };
}
