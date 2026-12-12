import type { EnvironmentId, ThreadId } from "@t3tools/contracts";
import { Atom } from "effect/reactivity";

import { m } from "../../i18n/messages";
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

/** A bot's own chat, whose alerts its in-app card shows while the app is open. */
export const botThreadDeepLinks = (): ReadonlySet<string> =>
  new Set(
    appAtomRegistry
      .get(environmentBots.environmentBotsAtom)
      .map(({ environmentId, bot }) => threadDeepLink(environmentId, bot.threadId)),
  );

/** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
export function installBotInAppNotices(): () => void {
  const memories = new Map<string, BotNoticeMemory>();
  // Opening the chat or session another way answers the card too.
  const stopOnScreen = subscribeThreadDeepLinkOnScreen((onScreen) => {
    const current = appAtomRegistry.get(botInAppNoticeAtom);
    if (
      current !== null &&
      (onScreen === threadDeepLink(current.environmentId, current.botThreadId) ||
        onScreen === threadDeepLink(current.environmentId, current.openThreadId))
    ) {
      appAtomRegistry.set(botInAppNoticeAtom, null);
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
        if (announcement === null || !isAppActive()) continue;
        const onScreen = threadDeepLinkOnScreenNow();
        if (
          onScreen === threadDeepLink(environmentId, bot.threadId) ||
          onScreen === threadDeepLink(environmentId, announcement.openThreadId)
        ) {
          continue;
        }
        const requestedAt = Date.parse(shell?.latestRun?.requestedAt ?? "");
        appAtomRegistry.set(botInAppNoticeAtom, {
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
    stopOnScreen();
    stopBots();
  };
}
