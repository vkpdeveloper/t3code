import type { DesktopPetPermission } from "@t3tools/contracts/ipc";
import { T, useGT } from "gt-react";
import { MicIcon, MonitorIcon, TextCursorInputIcon } from "~/lib/icons";

import { isElectron } from "~/env";
import { useEnvironmentBots } from "../../state/bots";
import { useEnvironments } from "../../state/environments";
import { PermissionChecklist, type PermissionItem } from "../permissions/PermissionChecklist";
import { usePermissionStatus } from "../permissions/usePermissionStatus";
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
            description: gt`Lets your pet look at your screen, and watch the window you're in, when you ask.`,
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
          ? gt`Your system may ask you to reopen T3 Code after you allow screen recording.`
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
          {chosen.entry.bot.morningBrief == null ? null : (
            <SettingsRow
              {...searchableSetting("pets-speak-brief")}
              devicePreference
              control={
                <Switch
                  checked={settings.petsSpeakBrief}
                  onCheckedChange={(checked) =>
                    updateSettings({ petsSpeakBrief: Boolean(checked) })
                  }
                  aria-label={gt`Read the brief aloud`}
                />
              }
            />
          )}
        </div>
      ) : null}
    </SettingsRow>
  );
}
