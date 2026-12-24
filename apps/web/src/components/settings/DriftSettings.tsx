import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import type { ProviderInstanceId } from "@t3tools/contracts/providerInstance";
import type { SnapShotKeyChord } from "@t3tools/contracts/settings";
import { parseKeybindingShortcut } from "@t3tools/shared/keybindings";
import { createModelSelection } from "@t3tools/shared/model";
import { useNavigate } from "@tanstack/react-router";
import { T, useGT, useMessages } from "gt-react";
import { type KeyboardEvent, useState } from "react";

import { isElectron } from "~/env";
import { MicIcon } from "~/lib/icons";
import { useClientSettings } from "../../hooks/useSettings";
import { getCustomModelOptionsByInstance } from "../../modelSelection";
import { useVoiceTranscriptionDestination } from "../../speech/useEnvironmentSpeechInput";
import { usePrimaryEnvironmentId, useEnvironment } from "../../state/environments";
import { useDriftState } from "../../state/drift";
import { previewEnvironment } from "../../state/preview";
import { useEnvironmentQuery } from "../../state/query";
import { useBotModelChoices } from "../bots/BotModelField";
import {
  ComposerEffortColumn,
  describeComposerEffort,
  SpeedControl,
} from "../chat/ComposerModelEffort";
import { ProviderModelPicker } from "../chat/ProviderModelPicker";
import type { TraitsSelectionInput } from "../chat/TraitsPicker";
import { SnapShotShortcutKeys } from "../desktop/SnapShotShortcutKeys";
import { setDriftShortcutSuspended, useDriftShortcutState } from "../drift/driftShortcutState";
import { PermissionChecklist, type PermissionItem } from "../permissions/PermissionChecklist";
import { usePermissionStatus } from "../permissions/usePermissionStatus";
import { Button } from "../ui/button";
import { Switch } from "../ui/switch";
import { ComputerUseSetupDialog } from "./AgentUseSetupDialogs";
import { keybindingFromKeyboardEvent } from "./KeybindingsSettings.logic";
import {
  SETTINGS_PICKER_TRIGGER_CLASSNAME,
  SettingsPageContainer,
  SettingsRow,
  SettingsSection,
  SettingsUnavailableGroup,
} from "./settingsLayout";
import { useSearchableSetting } from "./settingsSearch";
import { useScopedSettings, useUpdateScopedSettings } from "./useScopedSettings";

// These agents get only T3 Code's own tools, so Computer Use never reaches them.
const NO_COMPUTER_USE_DRIVERS = new Set(["pi", "muse"]);

/** Settings, Drift: Computer Use you talk to, from a shortcut anywhere on the desktop. */
export function DriftSettingsPage() {
  const gt = useGT();
  const environmentId = usePrimaryEnvironmentId();
  const enabled = useClientSettings((settings) => settings.driftEnabled);
  return (
    <SettingsPageContainer>
      <SettingsSection id="drift-section" title={gt`Drift`} hideTitle>
        <SettingsUnavailableGroup
          message={isElectron ? undefined : gt`Drift lives in the T3 Code desktop app.`}
        >
          {isElectron && environmentId !== null ? (
            <DriftRows environmentId={environmentId} />
          ) : null}
        </SettingsUnavailableGroup>
      </SettingsSection>
      {isElectron && enabled ? <DriftPermissions /> : null}
      {isElectron && enabled && environmentId !== null ? (
        <DriftRecent environmentId={environmentId} />
      ) : null}
    </SettingsPageContainer>
  );
}

function DriftRows({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  const searchableSetting = useSearchableSetting();
  const settings = useScopedSettings();
  const updateSettings = useUpdateScopedSettings();
  const computerUse = useEnvironmentQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId, input: {} }),
  );
  const supported = computerUse.data?.supported !== false;
  return (
    <SettingsRow
      {...searchableSetting("drift")}
      devicePreference
      description={
        supported
          ? gt`Press the shortcut, then just talk. Drift listens and works on your Mac with Computer Use until you press it again.`
          : gt`Drift works through Computer Use, which runs only on a Mac.`
      }
      control={
        <Switch
          checked={settings.driftEnabled}
          disabled={!supported}
          onCheckedChange={(checked) => updateSettings({ driftEnabled: Boolean(checked) })}
          aria-label={gt`Drift`}
        />
      }
    >
      {settings.driftEnabled && supported ? (
        <div className="mt-2 mb-2 border-l-2 border-hairline ps-3">
          <ShortcutRow />
          <ComputerUseRow
            environmentId={environmentId}
            ready={
              computerUse.data?.installed === true &&
              computerUse.data.accessibility === true &&
              computerUse.data.screenRecording === true
            }
            onSetUp={computerUse.refresh}
          />
          <VoiceRow />
          <SettingsRow
            {...searchableSetting("drift-model")}
            devicePreference
            control={
              <DriftModelPicker
                environmentId={environmentId}
                value={settings.driftModelSelection}
                onChange={(driftModelSelection) => updateSettings({ driftModelSelection })}
              />
            }
          />
        </div>
      ) : null}
    </SettingsRow>
  );
}

/** Records a new chord while Drift lets go of its shortcut, which would otherwise never reach the page. */
function ShortcutRow() {
  const gt = useGT();
  const searchableSetting = useSearchableSetting();
  const shortcut = useClientSettings((settings) => settings.driftShortcut);
  const updateSettings = useUpdateScopedSettings();
  const { registered } = useDriftShortcutState();
  const [recording, setRecording] = useState(false);
  const stop = () => {
    setRecording(false);
    setDriftShortcutSuspended(false);
  };
  const record = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!recording || event.key === "Tab" || event.repeat) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") {
      stop();
      return;
    }
    // A global shortcut without a modifier would take that key from every app.
    if (!event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) return;
    const input = keybindingFromKeyboardEvent(event, navigator.platform);
    const next = input === null ? null : parseKeybindingShortcut(input);
    if (next === null) return;
    stop();
    updateSettings({ driftShortcut: next satisfies SnapShotKeyChord });
  };
  return (
    <SettingsRow
      {...searchableSetting("drift-shortcut")}
      devicePreference
      description={
        registered === false ? (
          <span className="text-destructive">
            <T>Another app uses this shortcut. Choose another.</T>
          </span>
        ) : (
          <T>Turns Drift on and off.</T>
        )
      }
      control={
        <Button
          type="button"
          size="xs"
          variant={recording ? "secondary" : "outline"}
          aria-pressed={recording}
          aria-label={gt`Change Drift's shortcut`}
          data-keybinding-capture={recording ? "" : undefined}
          onClick={() => {
            setDriftShortcutSuspended(true);
            setRecording(true);
          }}
          onKeyDown={record}
          onBlur={stop}
        >
          {recording ? gt`Press shortcut…` : <SnapShotShortcutKeys shortcut={shortcut} />}
        </Button>
      }
    />
  );
}

function ComputerUseRow({
  environmentId,
  ready,
  onSetUp,
}: {
  readonly environmentId: EnvironmentId;
  readonly ready: boolean;
  readonly onSetUp: () => void;
}) {
  const searchableSetting = useSearchableSetting();
  const label = useEnvironment(environmentId)?.label ?? "";
  const [open, setOpen] = useState(false);
  return (
    <SettingsRow
      {...searchableSetting("drift-computer-use")}
      control={
        <div className="flex items-center gap-2">
          {ready ? (
            <span className="text-muted-foreground text-xs">
              <T>Ready</T>
            </span>
          ) : (
            <Button size="xs" variant="outline" onClick={() => setOpen(true)}>
              <T>Set up</T>
            </Button>
          )}
          {open ? (
            <ComputerUseSetupDialog
              environments={[{ environmentId, label }]}
              onClose={() => {
                setOpen(false);
                onSetUp();
              }}
            />
          ) : null}
        </div>
      }
    />
  );
}

/** Drift transcribes with the Voice settings, exactly as dictation does. */
function VoiceRow() {
  const searchableSetting = useSearchableSetting();
  const navigate = useNavigate();
  const destination = useVoiceTranscriptionDestination();
  return (
    <SettingsRow
      {...searchableSetting("drift-voice")}
      control={
        <div className="flex min-w-0 items-center gap-2">
          {destination.label === null ? null : (
            <span className="truncate text-muted-foreground text-xs">{destination.label}</span>
          )}
          <Button
            size="xs"
            variant="outline"
            onClick={() =>
              void navigate({ to: "/settings/voice", hash: "voice-transcription-destination" })
            }
          >
            {destination.label === null ? <T>Set up</T> : <T>Change</T>}
          </Button>
        </div>
      }
    />
  );
}

/** The composer's model picker, with its effort column and speed, for Drift's requests. */
function DriftModelPicker({
  environmentId,
  value,
  onChange,
}: {
  readonly environmentId: EnvironmentId;
  readonly value: ModelSelection | null;
  readonly onChange: (selection: ModelSelection) => void;
}) {
  const gt = useGT();
  const messages = useMessages();
  const effortDisplay = useClientSettings((settings) => settings.effortDisplay);
  const { settings, providers, instanceEntries, defaultSelection } =
    useBotModelChoices(environmentId);
  const shown = value ?? defaultSelection;
  const instanceId = shown?.instanceId ?? instanceEntries[0]?.instanceId;
  if (instanceId === undefined) return null;
  const model = shown?.model ?? "";
  const entry = instanceEntries.find((candidate) => candidate.instanceId === instanceId);
  const pick = (nextInstanceId: ProviderInstanceId, nextModel: string) =>
    onChange(createModelSelection(nextInstanceId, nextModel));
  const traits: TraitsSelectionInput | null =
    entry === undefined || model === ""
      ? null
      : {
          provider: entry.driverKind,
          instanceId,
          models: entry.models,
          model,
          modelOptions: shown?.options ?? [],
          allowPromptInjectedEffort: false,
          onModelOptionsChange: (options) =>
            onChange(createModelSelection(instanceId, model, options)),
        };
  const effort = describeComposerEffort(traits, effortDisplay, "sm", messages);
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
      triggerClassName={SETTINGS_PICKER_TRIGGER_CLASSNAME}
      triggerAriaLabel={gt`Drift's model`}
      triggerSuffix={effort.suffix}
      triggerDetail={effort.detail}
      effortColumn={<ComposerEffortColumn traits={traits} />}
      footer={
        traits === null ? undefined : (
          <div className="flex items-center gap-2 border-t border-border/70 bg-muted/40 px-3 py-2 empty:hidden">
            <SpeedControl traits={traits} />
          </div>
        )
      }
      getModelDisabledReason={(candidate) => {
        const driver = instanceEntries.find((item) => item.instanceId === candidate)?.driverKind;
        return driver !== undefined && NO_COMPUTER_USE_DRIVERS.has(driver)
          ? gt`Computer Use doesn't work with this agent yet.`
          : null;
      }}
      onInstanceModelChange={pick}
    />
  );
}

const NO_PERMISSIONS = { supported: true, microphone: false };

/** What T3 Code itself needs here: the microphone Drift listens with. */
function DriftPermissions() {
  const gt = useGT();
  const bridge = window.desktopBridge;
  const permissions = usePermissionStatus(async () => {
    if (bridge?.getPetPermissions === undefined) return NO_PERMISSIONS;
    const current = await bridge.getPetPermissions();
    return { supported: true, microphone: current.microphone };
  }, NO_PERMISSIONS);
  if (bridge?.getPetPermissions === undefined) return null;
  const items: Array<PermissionItem> = [
    {
      id: "microphone",
      icon: <MicIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden />,
      title: gt`Microphone`,
      description: gt`Lets Drift hear you.`,
      granted: permissions.status.microphone,
      onAllow: () => void bridge.requestPetPermission?.("microphone"),
    },
  ];
  return (
    <SettingsSection id="drift-permissions" title={gt`Permissions`}>
      <div className="px-4 py-2.5">
        <PermissionChecklist permissions={items} />
      </div>
    </SettingsSection>
  );
}

/** What Drift did lately: each thing the user said, and the agent's last words on it. */
function DriftRecent({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  const state = useDriftState(environmentId);
  const recent = state?.recent ?? [];
  if (recent.length === 0) return null;
  const status = {
    working: gt`Working`,
    done: null,
    stopped: gt`Stopped`,
    failed: gt`Failed`,
    ignored: gt`Not for Drift`,
  } as const;
  return (
    <SettingsSection id="drift-recent" title={gt`Recent`}>
      <ol className="divide-y divide-hairline">
        {recent.toReversed().map((request) => (
          <li key={request.id} className="grid gap-0.5 px-4 py-2.5">
            <div className="flex items-baseline gap-2">
              <span className="min-w-0 flex-1 text-sm">{request.said}</span>
              {status[request.status] === null ? null : (
                <span className="shrink-0 text-muted-foreground text-xs">
                  {status[request.status]}
                </span>
              )}
            </div>
            {request.reply === null ? null : (
              <span className="text-muted-foreground text-xs">{request.reply}</span>
            )}
          </li>
        ))}
      </ol>
    </SettingsSection>
  );
}
