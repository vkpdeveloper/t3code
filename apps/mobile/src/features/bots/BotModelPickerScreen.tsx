import { useAtom } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";

import { buildModelOptions, groupByProvider } from "../../lib/modelOptions";
import { useEnvironmentServerConfig } from "../../state/entities";
import { ThreadSettingsPickerScreen } from "../threads/ThreadSettingsSheet";
import { botModelDraftAtom } from "./BotFormFields";

export type BotModelParams = {
  readonly environmentId: string;
  readonly draftKey: string;
  readonly projectId?: string;
};

/** The model picker threads use, with its reasoning and options, editing a bot form's model. */
export function BotModelPickerScreen({ route }: StaticScreenProps<BotModelParams>) {
  const navigation = useNavigation();
  const environmentId = EnvironmentId.make(route.params.environmentId);
  const projectId =
    route.params.projectId === undefined ? null : ProjectId.make(route.params.projectId);
  const [draft, setDraft] = useAtom(botModelDraftAtom(route.params.draftKey));
  const selected = draft?.value ?? null;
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
      onSelectModel={(option) => setDraft({ value: option.selection })}
      onUpdateOptionSelections={(options) => {
        if (selected !== null) setDraft({ value: { ...selected, options } });
      }}
      onClose={() => navigation.goBack()}
    />
  );
}
