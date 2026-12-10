import { useAtom } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId, ProjectId } from "@t3tools/contracts";

import { buildModelOptions, groupByProvider } from "../../lib/modelOptions";
import { resolveProviderOptionDescriptors } from "../../lib/providerOptions";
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
  const selectedOption = models.find(
    (option) =>
      option.selection.instanceId === selected?.instanceId &&
      option.selection.model === selected.model,
  );
  return (
    <ThreadSettingsPickerScreen
      environmentId={environmentId}
      projectId={projectId}
      cwd={null}
      {...(selected === null ? {} : { providerInstanceId: selected.instanceId })}
      providerGroups={groupByProvider(models)}
      selectedModel={selected}
      // A bot has no prompt here, so no option is controlled by one.
      prompt=""
      onPromptChange={() => {}}
      onSelectModel={(option) => setDraft({ value: option.selection })}
      optionDescriptors={resolveProviderOptionDescriptors({
        capabilities: selectedOption?.capabilities,
        selections: selected?.options,
      })}
      onUpdateOptionSelections={(options) => {
        if (selected !== null) setDraft({ value: { ...selected, options } });
      }}
      onClose={() => navigation.goBack()}
    />
  );
}
