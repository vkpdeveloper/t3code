import { T, useGT } from "gt-react";

import { useEnvironmentBots } from "../../state/bots";
import { useEnvironments } from "../../state/environments";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../ui/select";
import { Switch } from "../ui/switch";
import { SettingsRow } from "./settingsLayout";
import { useSearchableSetting } from "./settingsSearch";
import { useScopedSettings, useUpdateScopedSettings } from "./useScopedSettings";

/** The one bot pet on the desktop: on or off, which bot, and whether it reads replies aloud. */
export function DesktopPetRow() {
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
      description={gt`One bot's pet stays on your desktop. Click it to talk, double-click to open its chat, right-click to switch, resize or hide it.`}
      control={
        <Switch
          checked={settings.desktopPetsEnabled}
          onCheckedChange={(checked) => updateSettings({ desktopPetsEnabled: Boolean(checked) })}
          aria-label={gt`Show a pet on the desktop`}
        />
      }
    >
      {settings.desktopPetsEnabled && chosen !== undefined ? (
        <div className="mt-2 mb-2 border-l-2 border-border/60 ps-3">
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
        </div>
      ) : null}
    </SettingsRow>
  );
}
