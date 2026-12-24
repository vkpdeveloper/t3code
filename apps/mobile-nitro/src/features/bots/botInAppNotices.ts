import { createBotNotices } from "@t3tools/client-runtime/state/bot-notices";
import * as Atom from "effect/reactivity/Atom";

import { currentFormattingLocale, m } from "../../i18n/messages.ts";
import { activeNavigationRouteAtom } from "../../navigation/rootNavigation.ts";
import { currentAppState } from "../../platform/deviceSignals.ts";
import { t3Platform } from "../../platform/native.ts";
import { environmentBots } from "../../state/bots.ts";
import { environmentPresentations, environmentShell } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { environmentThreadShells, threadEnvironment } from "../../state/threads.ts";
import { upcomingTime } from "./chatTime.ts";

export type { BotInAppNotice } from "@t3tools/client-runtime/state/bot-notices";

export const botNotices = createBotNotices({
  registry: appAtomRegistry,
  environmentBotsAtom: environmentBots.environmentBotsAtom,
  threadShellAtom: environmentThreadShells.quietThreadShellAtom,
  okCardsAtom: serverEnvironment.botOkCards,
  serverConfigAtom: serverEnvironment.configValueAtom,
  connectionPhaseAtom: environmentPresentations.connectionPhaseAtom,
  shellStatusAtom: environmentShell.statusAtom,
  commands: {
    answerBotOk: serverEnvironment.answerBotOk,
    retryBotRun: serverEnvironment.retryBotRun,
    respondToApproval: threadEnvironment.respondToApproval,
    respondToUserInput: threadEnvironment.respondToUserInput,
  },
  messages: () => m,
  formatTime: (at) => upcomingTime(currentFormattingLocale(), new Date(at), Date.now()),
  isAppActive: () => currentAppState() === "active",
  isOnScreen: (ref) => {
    const { threadRef } = appAtomRegistry.get(activeNavigationRouteAtom);
    return threadRef?.environmentId === ref.environmentId && threadRef.threadId === ref.threadId;
  },
  subscribeOnScreen: (listener) => appAtomRegistry.subscribe(activeNavigationRouteAtom, listener),
});

export const {
  noticeAtom: botInAppNoticeAtom,
  hold: holdBotInAppNotice,
  close: closeBotInAppNotice,
  answer: answerBotInAppNotice,
  answerInWords: answerBotInAppNoticeInWords,
} = botNotices;

// Joined, so a bot list that changed in any other way does not reach native code again.
const botThreadsAtom = Atom.make((get) =>
  get(environmentBots.environmentBotsAtom)
    .map(({ environmentId, bot }) => `${environmentId}/${bot.threadId}`)
    .join("\n"),
).pipe(Atom.withLabel("nitro:bot-threads"));

/** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
export function installBotInAppNotices(): () => void {
  // The card replaces the system's banner while the app is open.
  const stopThreads = appAtomRegistry.subscribe(
    botThreadsAtom,
    (threads) => t3Platform().setForegroundBotThreads(threads === "" ? [] : threads.split("\n")),
    { immediate: true },
  );
  const stopNotices = botNotices.install();
  return () => {
    stopThreads();
    t3Platform().setForegroundBotThreads([]);
    stopNotices();
  };
}
