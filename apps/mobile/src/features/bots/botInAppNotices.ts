import { createBotNotices } from "@t3tools/client-runtime/state/bot-notices";
import { getLocale, getMessages } from "gt-react-native";

import { isAppActive } from "../../lib/appState";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBots } from "../../state/bots";
import { environmentPresentations } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { environmentShell } from "../../state/shell";
import { environmentThreadShells, threadEnvironment } from "../../state/threads";
import {
  subscribeThreadDeepLinkOnScreen,
  threadDeepLinkOnScreenNow,
} from "../agent-awareness/notificationNavigation";
import { threadDeepLink } from "../agent-awareness/notificationPayload";
import { daysBefore, formatBotDate } from "./botTime";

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
  messages: getMessages,
  formatTime: (at) => {
    const date = new Date(at);
    const kind = daysBefore(date, new Date()) === 0 ? "time" : "dateTime";
    return formatBotDate(kind, getLocale(), date);
  },
  isAppActive,
  isOnScreen: (ref) =>
    threadDeepLinkOnScreenNow() === threadDeepLink(ref.environmentId, ref.threadId),
  subscribeOnScreen: subscribeThreadDeepLinkOnScreen,
});

export const {
  noticeAtom: botInAppNoticeAtom,
  hold: holdBotInAppNotice,
  close: closeBotInAppNotice,
  answer: answerBotInAppNotice,
  answerInWords: answerBotInAppNoticeInWords,
  /** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
  install: installBotInAppNotices,
} = botNotices;

/** A bot's own chat, whose alerts its in-app card shows while the app is open. */
export const botThreadDeepLinks = (): ReadonlySet<string> =>
  new Set(
    appAtomRegistry
      .get(environmentBots.environmentBotsAtom)
      .map(({ environmentId, bot }) => threadDeepLink(environmentId, bot.threadId)),
  );
