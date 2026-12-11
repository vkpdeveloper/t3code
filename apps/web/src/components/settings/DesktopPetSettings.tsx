import { useAtomValue } from "@effect/atom-react";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import type { BotMorningBrief } from "@t3tools/contracts";
import { T, useGT, useMessages } from "gt-react";
import { useState } from "react";

import { type EnvironmentBot, useEnvironmentBots } from "../../state/bots";
import { useEnvironments } from "../../state/environments";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { toastBotFailure } from "../bots/botFailureToast";
import { Input } from "../ui/input";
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
