import { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { StackActions, useNavigation } from "@react-navigation/native";
import { Keyboard } from "react-native";

import { environmentBotKey, useBot, type EnvironmentBot } from "../../state/bots";
import { useAdaptiveWorkspaceLayout } from "../layout/adaptive-workspace-context";
import {
  startOpeningDetail,
  useSelectWorkspaceDetail,
} from "../layout/workspace/useSelectWorkspaceDetail";
import type { WorkspaceDetail } from "../layout/workspace/workspace-detail-selection";

export type BotRouteParams = {
  readonly environmentId: string;
  readonly botId: string;
};

export const botRouteParams = (entry: EnvironmentBot): BotRouteParams => ({
  environmentId: String(entry.environmentId),
  botId: String(entry.bot.id),
});

/** The bot a route names; null once it is deleted or its machine stops listing it. */
export function useRouteBot(params: BotRouteParams): EnvironmentBot | null {
  return useBot(
    environmentBotKey(EnvironmentId.make(params.environmentId), BotId.make(params.botId)),
  );
}

type BotThreadTarget = Pick<EnvironmentBot, "environmentId"> & { readonly threadId: string };

const threadDetail = (entry: BotThreadTarget): WorkspaceDetail => ({
  name: "Thread",
  params: { environmentId: String(entry.environmentId), threadId: entry.threadId },
});

/** Opens the bot's own thread the way selecting a thread row does. */
export function useOpenBotThread() {
  const selectDetail = useSelectWorkspaceDetail();
  return (entry: BotThreadTarget) => selectDetail(threadDetail(entry));
}

/**
 * Opens a session from the bot's chat or its Sessions page on top of them, so Back returns there.
 * With columns it selects, as a list row does: a thread beside the list draws no Back to a bot
 * page, so the list is the way back.
 */
export function useDrillIntoBotThread() {
  const navigation = useNavigation();
  const { layout } = useAdaptiveWorkspaceLayout();
  const selectDetail = useSelectWorkspaceDetail();
  return (entry: BotThreadTarget) => {
    const detail = threadDetail(entry);
    if (layout.usesSplitView) {
      selectDetail(detail);
      return;
    }
    // The bot's chat keeps its keyboard up, which would otherwise stay over the session.
    Keyboard.dismiss();
    startOpeningDetail(detail);
    navigation.dispatch(StackActions.push(detail.name, detail.params));
  };
}

export type BotPage =
  | "BotProfile"
  | "BotMemory"
  | "BotFiles"
  | "BotSkills"
  | "BotActivity"
  | "BotSessions"
  | "BotRoutines"
  | "BotSecrets"
  | "BotSettings";

export function useOpenBotPage() {
  const navigation = useNavigation();
  return (page: BotPage, entry: EnvironmentBot) => navigation.navigate(page, botRouteParams(entry));
}
