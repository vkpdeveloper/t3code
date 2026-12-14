import { BotId, EnvironmentId } from "@t3tools/contracts";
import { useNavigation } from "@react-navigation/native";

import { environmentBotKey, useBot, type EnvironmentBot } from "../../state/bots";
import { useSelectWorkspaceDetail } from "../layout/workspace/useSelectWorkspaceDetail";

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

/** Opens the bot's own thread the way selecting a thread row does. */
export function useOpenBotThread() {
  const selectDetail = useSelectWorkspaceDetail();
  return (entry: Pick<EnvironmentBot, "environmentId"> & { readonly threadId: string }) =>
    selectDetail({
      name: "Thread",
      params: { environmentId: String(entry.environmentId), threadId: entry.threadId },
    });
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
