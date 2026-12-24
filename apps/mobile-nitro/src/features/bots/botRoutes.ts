import type { EnvironmentId, RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";

import { openAppLink } from "../../navigation/rootNavigation.ts";
import { selectSplitDetail, useSplitRole } from "../../navigation/splitView.ts";
import type { BotRouteParams, BotRoutes, DetailRoutes } from "../../routes.ts";
import { environmentBotKey, useBot, type EnvironmentBot } from "../../state/bots.ts";

export const botRouteParams = (entry: EnvironmentBot): BotRouteParams => ({
  environmentId: entry.environmentId,
  botId: entry.bot.id,
});

/** The bot a route names; null once it is deleted or its machine stops listing it. */
export function useRouteBot(params: BotRouteParams): EnvironmentBot | null {
  return useBot(environmentBotKey(params.environmentId, params.botId));
}

export type BotThreadTarget = {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  /** Shown while the thread loads. */
  readonly title?: string;
  /** In a bot's chat: the run to open at. */
  readonly runId?: RunId;
};

export const botChatTarget = (entry: EnvironmentBot): BotThreadTarget => ({
  environmentId: entry.environmentId,
  threadId: entry.bot.threadId,
  title: entry.bot.name,
});

const threadParams = (target: BotThreadTarget): DetailRoutes["Thread"] => ({
  environmentId: target.environmentId,
  threadId: target.threadId,
  title: target.title ?? "",
  subtitle: "",
  ...(target.runId === undefined ? {} : { botRunId: target.runId }),
});

/** Opens a bot's own chat from a list, the way selecting a thread row does. */
export function useSelectBotThread() {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const role = useSplitRole();
  return (target: BotThreadTarget) =>
    selectSplitDetail<DetailRoutes, "Thread">(navigation, role, "Thread", threadParams(target));
}

/** Opens a thread on top of the page it is opened from, so Back returns there. */
export function usePushBotThread() {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  return (target: BotThreadTarget) => navigation.push("Thread", threadParams(target));
}

/** Opens a bot's chat in Chats from anywhere: a sheet, a notification, a share. */
export const openBotChat = (target: BotThreadTarget) =>
  openAppLink({
    kind: "thread",
    environmentId: target.environmentId,
    threadId: target.threadId,
  });

/** The pages that take only the bot they are about. */
export type BotPageName = Exclude<
  keyof BotRoutes,
  | "BotPeek"
  | "BotCreate"
  | "BotAddPet"
  | "BotTeachMotion"
  | "BotWatch"
  | "BotReactions"
  | "BotMessageText"
>;

export function useOpenBotPage() {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  return (page: BotPageName, entry: EnvironmentBot) => navigation.push(page, botRouteParams(entry));
}
