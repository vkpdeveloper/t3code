import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId, ModelSelection } from "@t3tools/contracts";
import { createModelSelection } from "@t3tools/shared/model";

import { useEnvironmentSettings } from "../../hooks/useSettings";
import { getCustomModelOptionsByInstance } from "../../modelSelection";
import { providerInstanceEntriesFor } from "../../providerInstances";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { ProviderModelPicker } from "../chat/ProviderModelPicker";
import { scheduledTaskDefaultModel } from "../settings/scheduledTasksSettings.logic";
import { SETTINGS_PICKER_TRIGGER_CLASSNAME } from "../settings/settingsLayout";

/** The environment's providers and the model a new bot starts with. */
export function useBotModelChoices(environmentId: EnvironmentId) {
  const settings = useEnvironmentSettings(environmentId);
  const providers =
    useAtomValue(serverEnvironment.providersValueAtom(environmentId)) ?? EMPTY_SERVER_PROVIDERS;
  const instanceEntries = providerInstanceEntriesFor(providers, settings, null);
  return {
    settings,
    providers,
    instanceEntries,
    defaultSelection: scheduledTaskDefaultModel(settings, null, instanceEntries),
  };
}

export function BotModelPicker({
  environmentId,
  value,
  onChange,
  disabled = false,
  ariaLabel,
}: {
  readonly environmentId: EnvironmentId;
  readonly value: ModelSelection | null;
  readonly onChange: (selection: ModelSelection) => void;
  readonly disabled?: boolean;
  readonly ariaLabel?: string;
}) {
  const { settings, providers, instanceEntries, defaultSelection } =
    useBotModelChoices(environmentId);
  const shown = value ?? defaultSelection;
  const instanceId = shown?.instanceId ?? instanceEntries[0]?.instanceId;
  if (instanceId === undefined) return null;
  const model = shown?.model ?? "";
  return (
    <ProviderModelPicker
      environmentId={environmentId}
      activeInstanceId={instanceId}
      model={model}
      lockedProvider={null}
      instanceEntries={instanceEntries}
      modelOptionsByInstance={getCustomModelOptionsByInstance(
        settings,
        providers,
        instanceId,
        model,
      )}
      isComposerOwned={false}
      disabled={disabled}
      triggerClassName={SETTINGS_PICKER_TRIGGER_CLASSNAME}
      {...(ariaLabel === undefined ? {} : { triggerAriaLabel: ariaLabel })}
      onInstanceModelChange={(nextInstanceId, nextModel) =>
        onChange(createModelSelection(nextInstanceId, nextModel))
      }
    />
  );
}
