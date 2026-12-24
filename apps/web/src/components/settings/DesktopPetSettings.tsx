import { useAtomValue } from "@effect/atom-react";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import type { BotMorningBrief } from "@t3tools/contracts/bot";
import type { DesktopPetPermission } from "@t3tools/contracts/ipc";
import { T, useGT, useMessages } from "gt-react";
import { MicIcon, MonitorIcon, TextCursorInputIcon } from "~/lib/icons";
import { useState } from "react";

import { isElectron } from "~/env";
import type { EnvironmentBot } from "../../state/botEntries";
import { useEnvironmentBots } from "../../state/bots";
import { useEnvironments } from "../../state/environments";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { toastBotFailure } from "../bots/botFailureToast";
import { PermissionChecklist, type PermissionItem } from "../permissions/PermissionChecklist";
import { usePermissionStatus } from "../permissions/usePermissionStatus";
import { Input } from "../ui/input";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../ui/select";
import { Switch } from "../ui/switch";
import {
  SettingsPageContainer,
  SettingsRow,
  SettingsSection,
  SettingsUnavailableGroup,
} from "./settingsLayout";
import { useSearchableSetting } from "./settingsSearch";
import { useScopedSettings, useUpdateScopedSettings } from "./useScopedSettings";

/** Settings, Desktop pet: the pet itself, and what it may do on this computer. */
export function DesktopPetSettingsPage() {
  const gt = useGT();
  return (
    <SettingsPageContainer>
      <SettingsSection id="desktop-pet-section" title={gt`Desktop pet`}>
        <SettingsUnavailableGroup
          message={isElectron ? undefined : gt`The desktop pet lives in the T3 Code desktop app.`}
        >
          {isElectron ? <DesktopPetRow /> : null}
        </SettingsUnavailableGroup>
      </SettingsSection>
      {window.desktopBridge?.getPetPermissions === undefined ? null : <PetPermissionsSection />}
    </SettingsPageContainer>
  );
}

const NO_PERMISSIONS = {
  supported: true,
  "screen-recording": false,
  accessibility: false,
  microphone: false,
};

/** Each permission the pet uses, its status checked live, with Allow for what is missing. */
function PetPermissionsSection() {
  const gt = useGT();
  const bridge = window.desktopBridge;
  const permissions = usePermissionStatus(async () => {
    const current = await bridge!.getPetPermissions!();
    return {
      supported: current.screenSupported,
      "screen-recording": current.screenRecording,
      accessibility: current.accessibility,
      microphone: current.microphone,
    };
  }, NO_PERMISSIONS);
  const allow = (permission: DesktopPetPermission) => () =>
    void bridge?.requestPetPermission?.(permission);
  const icon = "size-4 shrink-0 text-muted-foreground";
  const items: Array<PermissionItem> = [
    ...(permissions.status.supported
      ? [
          {
            id: "screen-recording",
            icon: <MonitorIcon className={icon} aria-hidden />,
            title: gt`Screen recording`,
            description: gt`Lets your pet look at your screen when you click it, and watch the window you're in when you ask.`,
            granted: permissions.status["screen-recording"],
            onAllow: allow("screen-recording"),
          },
          {
            id: "accessibility",
            icon: <TextCursorInputIcon className={icon} aria-hidden />,
            title: gt`Accessibility`,
            description: gt`Lets it read the text in that window, so it understands what you're looking at.`,
            granted: permissions.status.accessibility,
            onAllow: allow("accessibility"),
          },
        ]
      : []),
    {
      id: "microphone",
      icon: <MicIcon className={icon} aria-hidden />,
      title: gt`Microphone`,
      description: gt`Lets you talk to it by holding it down.`,
      granted: permissions.status.microphone,
      onAllow: allow("microphone"),
    },
  ];
  return (
    <SettingsSection
      id="pet-permissions"
      title={gt`Permissions`}
      description={
        permissions.status.supported
          ? gt`Your pet only looks at your screen when you click it or ask it to watch. Your system may ask you to reopen T3 Code after you allow screen recording.`
          : gt`Your pet can't look at your screen on Linux yet.`
      }
    >
      <div className="px-4 py-2.5">
        <PermissionChecklist permissions={items} />
        {permissions.error === null ? null : (
          <p className="mt-2 text-xs text-muted-foreground">{permissions.error}</p>
        )}
      </div>
    </SettingsSection>
  );
}

/** The one bot pet on the desktop: on or off, which bot, and whether it reads replies aloud. */
function DesktopPetRow() {
  const gt = useGT();
  const searchableSetting = useSearchableSetting();
  const settings = useScopedSettings();
  const updateSettings = useUpdateScopedSettings();
  const bots = useEnvironmentBots();
  const { environments } = useEnvironments();
  const spansMachines = new Set(bots.map((entry) => entry.environmentId)).size > 1;
  const options = bots.map((entry) => {
    const machine = environments.find(
      (environment) => environment.environmentId === entry.environmentId,
    )?.label;
    return {
      entry,
      key: `${entry.environmentId}:${entry.bot.id}`,
      label:
        spansMachines && machine !== undefined
          ? gt`${{ name: entry.bot.name }} on ${{ machine }}`
          : entry.bot.name,
    };
  });
  const chosen = options.find((option) => option.key === settings.desktopPetKey) ?? options[0];
  return (
    <SettingsRow
      {...searchableSetting("desktop-pet")}
      devicePreference
      description={gt`One bot's pet stays on your desktop, wherever you drag it. Hold it to talk and right-click for more. With screen access, a click has it look at your screen and a double click has it watch.`}
      control={
        <Switch
          checked={settings.desktopPetsEnabled}
          onCheckedChange={(checked) => updateSettings({ desktopPetsEnabled: Boolean(checked) })}
          aria-label={gt`Show a pet on the desktop`}
        />
      }
    >
      {settings.desktopPetsEnabled && chosen !== undefined ? (
        <div className="mt-2 mb-2 border-l-2 border-hairline ps-3">
          <SettingsRow
            {...searchableSetting("desktop-pet-bot")}
            devicePreference
            control={
              <Select
                value={chosen.key}
                onValueChange={(value) => {
                  if (value) updateSettings({ desktopPetKey: value });
                }}
              >
                <SelectTrigger size="sm" className="w-full sm:w-48" aria-label={gt`Desktop pet`}>
                  <SelectValue>{chosen.label}</SelectValue>
                </SelectTrigger>
                <SelectPopup align="end" alignItemWithTrigger={false}>
                  {options.map((option) => (
                    <SelectItem hideIndicator key={option.key} value={option.key}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            }
          />
          <SettingsRow
            {...searchableSetting("pets-speak-replies")}
            devicePreference
            description={
              <T>Only answers to something you said to the pet, and only their first part.</T>
            }
            control={
              <Switch
                checked={settings.petsSpeakReplies}
                onCheckedChange={(checked) =>
                  updateSettings({ petsSpeakReplies: Boolean(checked) })
                }
                aria-label={gt`Pets speak replies`}
              />
            }
          />
          <MorningBriefRows key={chosen.key} entry={chosen.entry} />
        </div>
      ) : null}
    </SettingsRow>
  );
}

/** The desktop pet's bot hands the night over at a set time, and the pet can read it aloud. */
function MorningBriefRows({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const searchableSetting = useSearchableSetting();
  const settings = useScopedSettings();
  const updateSettings = useUpdateScopedSettings();
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const saved = entry.bot.morningBrief?.time ?? null;
  const [draft, setDraft] = useState(saved ?? DEFAULT_MORNING_BRIEF_TIME);
  const [lastSaved, setLastSaved] = useState(saved);
  if (saved !== lastSaved) {
    setLastSaved(saved);
    if (saved !== null) setDraft(saved);
  }
  const save = async (morningBrief: BotMorningBrief | null) => {
    const result = await updateBot({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, morningBrief },
    });
    toastBotFailure(gt`Could not save the morning brief`, result, m);
  };
  const saveDraft = () => {
    const brief = localMorningBrief(draft);
    if (brief !== null && brief.time !== saved) void save(brief);
  };
  return (
    <>
      <SettingsRow
        {...searchableSetting("desktop-pet-brief")}
        control={
          <div className="flex items-center gap-2">
            {saved === null ? null : (
              <Input
                type="time"
                className="w-32"
                value={draft}
                disabled={!canUpdate}
                aria-label={gt`Morning brief time`}
                onChange={(event) => setDraft(event.target.value)}
                onBlur={saveDraft}
                onKeyDown={(event) => {
                  if (event.key === "Enter") saveDraft();
                }}
              />
            )}
            <Switch
              checked={saved !== null}
              disabled={!canUpdate}
              onCheckedChange={(checked) => void save(checked ? localMorningBrief(draft) : null)}
              aria-label={gt`Morning brief`}
            />
          </div>
        }
      />
      {saved === null ? null : (
        <SettingsRow
          {...searchableSetting("pets-speak-brief")}
          devicePreference
          control={
            <Switch
              checked={settings.petsSpeakBrief}
              onCheckedChange={(checked) => updateSettings({ petsSpeakBrief: Boolean(checked) })}
              aria-label={gt`Read the brief aloud`}
            />
          }
        />
      )}
    </>
  );
}
