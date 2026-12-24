import { useAtom, useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId, type ProjectId } from "@t3tools/contracts/baseSchemas";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";

import { buildModelOptions, groupByProvider } from "../../lib/modelOptions";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentServerConfig } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { ThreadSettingsPickerScreen } from "../threads/ThreadSettingsSheet";
import { botModelDraftAtom } from "./BotFormFields";
import { type BotRouteParams, useRouteBot } from "./botRoutes";
import { useBotChanges } from "./useBotChanges";

type BotModelDraftParams = {
  readonly environmentId: string;
  readonly draftKey: string;
};

/**
 * The model picker threads use, with its reasoning and options. It edits the create form's model,
 * or the one an existing bot works alone with, saved on each pick.
 */
export function BotModelPickerScreen({
  route,
}: StaticScreenProps<BotModelDraftParams | BotRouteParams>) {
  return "botId" in route.params ? (
    <SavedBotModel params={route.params} />
  ) : (
    <DraftBotModel params={route.params} />
  );
}

function DraftBotModel({ params }: { readonly params: BotModelDraftParams }) {
  const [draft, setDraft] = useAtom(botModelDraftAtom(params.draftKey));
  return (
    <BotModelPicker
      environmentId={EnvironmentId.make(params.environmentId)}
      projectId={null}
      selected={draft?.value ?? null}
      onSelect={(value) => setDraft({ value })}
    />
  );
}

function SavedBotModel({ params }: { readonly params: BotRouteParams }) {
  const entry = useRouteBot(params);
  return entry === null ? null : <SavedBotModelPicker entry={entry} />;
}

function SavedBotModelPicker({ entry }: { readonly entry: EnvironmentBot }) {
  const { environmentId } = entry;
  const { bot, save } = useBotChanges(entry);
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  return (
    <BotModelPicker
      environmentId={environmentId}
      projectId={bot.projectId}
      selected={bot.routineModelSelection ?? bot.modelSelection}
      onSelect={(routineModelSelection) => {
        if (canUpdate) void save({ routineModelSelection });
      }}
    />
  );
}

function BotModelPicker(props: {
  readonly environmentId: EnvironmentId;
  readonly projectId: ProjectId | null;
  readonly selected: ModelSelection | null;
  readonly onSelect: (selection: ModelSelection) => void;
}) {
  const { environmentId, onSelect, projectId, selected } = props;
  const navigation = useNavigation();
  const config = useEnvironmentServerConfig(environmentId);
  const models = buildModelOptions(config, selected, undefined, projectId);
  return (
    <ThreadSettingsPickerScreen
      environmentId={environmentId}
      projectId={projectId}
      cwd={null}
      providerGroups={groupByProvider(models)}
      selectedModel={selected}
      // A bot has no prompt here, so no option is controlled by one.
      prompt=""
      onPromptChange={() => {}}
      onSelectModel={(option) => onSelect(option.selection)}
      onUpdateOptionSelections={(options) => {
        if (selected !== null) onSelect({ ...selected, options });
      }}
      onClose={() => navigation.goBack()}
    />
  );
}
