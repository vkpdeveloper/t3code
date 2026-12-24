import { useAtomValue } from "@effect/atom-react";
import { StackActions, useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { parseBotDailyRunCap } from "@t3tools/client-runtime/bots";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotReasoningLevel,
} from "@t3tools/contracts/bot";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { View } from "react-native";

import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Chip } from "../../components/ui/Chip";
import * as Dialog from "../../components/ui/Dialog";
import { ListActionRow } from "../../components/ui/ListActionRow";
import { ListSection } from "../../components/ui/ListSection";
import { ListToggleRow } from "../../components/ui/ListToggleRow";
import { NavigationRow } from "../../components/ui/NavigationRow";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { useBotCare } from "../../state/botStatus";
import { botPetEnvironment, type EnvironmentBot } from "../../state/bots";
import { useQuietThreadShell } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { useComposerDraftSettings } from "../../state/use-composer-drafts";
import type { ExistingThreadSettingsRouteParams } from "../threads/ThreadSettingsSheet";
import { alertBotFailure } from "./botFailureAlert";
import { BotMachineRow, BotModelRow, BotPetGrid, BotTextField } from "./BotFormFields";
import { BotPage } from "./BotPage";
import { useBotEnvironments } from "./botPresence";
import { botRouteParams, type BotRouteParams } from "./botRoutes";
import { BotTimeRow } from "./BotTimeRow";
import { BotVoiceField } from "./BotVoiceField";
import { usePickStartedPet } from "./petSprites";
import { useBotChanges, useTypedSetting } from "./useBotChanges";

type BotSettings = ReturnType<typeof useBotChanges>;

export function BotSettingsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Settings`}>
      {(entry) => <BotSettingsBody key={`${entry.environmentId}:${entry.bot.id}`} entry={entry} />}
    </BotPage>
  );
}

function BotSettingsBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const { environmentId } = entry;
  const gt = useGT();
  const navigation = useNavigation();
  const settings = useBotChanges(entry);
  const { bot, save } = settings;
  usePickStartedPet(environmentId, (pet) => void save({ pet }));
  const machine = useBotEnvironments().find(
    (environment) => environment.environmentId === environmentId,
  );
  const care = useBotCare(environmentId);
  const canChange = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const canAddPet = useAtomValue(botPetEnvironment.create.permissionAtom(environmentId));
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  return (
    <>
      <IdentityFields settings={settings} disabled={!canChange} />
      <ListSection title={gt`Pet`} separated>
        <BotPetGrid
          environmentId={environmentId}
          value={bot.pet}
          onChange={(pet) => {
            if (pet !== bot.pet) void save({ pet });
          }}
          disabled={!canChange}
        />
        <NavigationRow
          title={gt`Add your own pet`}
          className="bg-grouped-card"
          disabled={!canAddPet}
          onPress={() => navigation.navigate("BotAddPet", { environmentId: String(environmentId) })}
        />
        <NavigationRow
          title={gt`Teach a motion`}
          className="bg-grouped-card"
          disabled={!canTeach}
          onPress={() =>
            navigation.navigate("BotTeachMotion", {
              environmentId: String(environmentId),
              petId: String(bot.pet),
            })
          }
        />
      </ListSection>
      <ListSection title={gt`Chat`}>
        <ChatModelRow entry={entry} disabled={!canChange} />
      </ListSection>
      <AloneFields entry={entry} settings={settings} disabled={!canChange} />
      <ListSection title={gt({ context: "a bot following sessions" })`Watching`}>
        <ListToggleRow
          label={gt`Follow every session on this machine`}
          value={bot.watchAll !== "off"}
          onValueChange={(on) => void save({ watchAll: on ? "machine" : "off" })}
          disabled={!canChange}
        />
      </ListSection>
      {care ? <QuietHours settings={settings} disabled={!canChange} /> : null}
      <ListSection separated>
        {machine === undefined ? null : <BotMachineRow value={machine} />}
        <DeleteRow entry={entry} disabled={!canChange} />
      </ListSection>
    </>
  );
}

function IdentityFields(props: { readonly settings: BotSettings; readonly disabled: boolean }) {
  const { bot, send } = props.settings;
  const gt = useGT();
  const name = useTypedSetting(bot.name, async (text) => {
    const next = text.trim();
    if (next === "") return gt`A bot needs a name.`;
    return next === bot.name ? null : send({ name: next });
  });
  const instructions = useTypedSetting(bot.instructions, async (text) =>
    text.trim() === bot.instructions ? null : send({ instructions: text.trim() }),
  );
  const voice = useTypedSetting(bot.voice, (next) => send({ voice: next }));
  const antiJobs = useTypedSetting(bot.antiJobs, async (text) =>
    text.trim() === bot.antiJobs ? null : send({ antiJobs: text.trim() }),
  );
  const problem = name.problem ?? instructions.problem ?? voice.problem ?? antiJobs.problem;
  return (
    <ListSection separated problem={problem ?? undefined}>
      <BotTextField
        label={gt`Name`}
        value={name.value}
        onChange={name.change}
        maxLength={BOT_NAME_MAX_LENGTH}
        disabled={props.disabled}
      />
      <BotTextField
        label={gt`What it does`}
        value={instructions.value}
        onChange={instructions.change}
        maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
        multiline
        disabled={props.disabled}
      />
      <BotVoiceField value={voice.value} onChange={voice.change} disabled={props.disabled} />
      <BotTextField
        label={gt`Things it must not do`}
        value={antiJobs.value}
        onChange={antiJobs.change}
        maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
        multiline
        disabled={props.disabled}
      />
    </ListSection>
  );
}

function ChatModelRow(props: { readonly entry: EnvironmentBot; readonly disabled: boolean }) {
  const { bot, environmentId } = props.entry;
  const gt = useGT();
  const navigation = useNavigation();
  const thread = { environmentId, threadId: bot.threadId };
  const draftKey = scopedThreadKey(environmentId, bot.threadId);
  // A pick on another provider waits in the composer for the next message.
  const picked = useComposerDraftSettings(draftKey).modelSelection;
  const current = useQuietThreadShell(thread)?.modelSelection;
  return (
    <BotModelRow
      label={gt`Model`}
      environmentId={environmentId}
      projectId={bot.projectId}
      value={picked ?? current ?? bot.modelSelection}
      disabled={props.disabled}
      onPress={() =>
        navigation.dispatch(
          StackActions.push("ThreadSettingsSheet", {
            ...thread,
            draftKey,
          } satisfies ExistingThreadSettingsRouteParams),
        )
      }
    />
  );
}

function AloneFields(props: {
  readonly entry: EnvironmentBot;
  readonly settings: BotSettings;
  readonly disabled: boolean;
}) {
  const { bot, send, save } = props.settings;
  const gt = useGT();
  const navigation = useNavigation();
  const cap = useTypedSetting(
    bot.dailyRunCap === null ? "" : String(bot.dailyRunCap),
    async (text) => {
      const parsed = parseBotDailyRunCap(text);
      if (!parsed.valid) return gt`Use a whole number from 1 to 1000, or leave it empty.`;
      return parsed.value === bot.dailyRunCap ? null : send({ dailyRunCap: parsed.value });
    },
  );
  return (
    <ListSection title={gt`When it works alone`} separated problem={cap.problem ?? undefined}>
      <BotModelRow
        label={gt`Model`}
        environmentId={props.entry.environmentId}
        projectId={bot.projectId}
        value={bot.routineModelSelection}
        noneLabel={gt`Same as chat`}
        disabled={props.disabled}
        onPress={() => navigation.navigate("BotModel", botRouteParams(props.entry))}
      />
      {bot.routineModelSelection === null ? null : (
        <ListActionRow
          label={gt`Use the chat's model`}
          disabled={props.disabled}
          onPress={() => void save({ routineModelSelection: null })}
        />
      )}
      <ReasoningLimitField
        value={bot.reasoningLimit}
        onChange={(reasoningLimit) => void save({ reasoningLimit })}
        disabled={props.disabled}
      />
      <DailyCapField value={cap.value} onChange={cap.change} disabled={props.disabled} />
      <ListToggleRow
        label={gt`Keeps the whole chat in mind`}
        value={bot.rememberWholeConversation}
        onValueChange={(on) => void save({ rememberWholeConversation: on })}
        disabled={props.disabled}
      />
    </ListSection>
  );
}

const DEFAULT_QUIET_HOURS = { from: "22:00", to: "07:00" };

function QuietHours(props: { readonly settings: BotSettings; readonly disabled: boolean }) {
  const { bot, save } = props.settings;
  const gt = useGT();
  const quiet = bot.quietHours ?? null;
  const set = (hours: { readonly from: string; readonly to: string }) =>
    void save({
      quietHours: {
        from: hours.from,
        to: hours.to,
        timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC",
      },
    });
  return (
    <ListSection separated footer={gt`Only what needs you notifies you then.`}>
      <ListToggleRow
        label={gt`Quiet hours`}
        value={quiet !== null}
        onValueChange={(on) => (on ? set(DEFAULT_QUIET_HOURS) : void save({ quietHours: null }))}
        disabled={props.disabled}
      />
      {quiet === null ? null : (
        <BotTimeRow
          key="from"
          label={gt({ context: "start of a time span" })`From`}
          value={quiet.from}
          disabled={props.disabled}
          onChange={(from) => set({ ...quiet, from })}
        />
      )}
      {quiet === null ? null : (
        <BotTimeRow
          key="to"
          label={gt({ context: "end of a time span" })`To`}
          value={quiet.to}
          disabled={props.disabled}
          onChange={(to) => set({ ...quiet, to })}
        />
      )}
    </ListSection>
  );
}

function DeleteRow(props: { readonly entry: EnvironmentBot; readonly disabled: boolean }) {
  const { bot, environmentId } = props.entry;
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const deleteBot = useAtomCommand(serverEnvironment.deleteBot, "bot delete");
  const [deleting, setDeleting] = useState(false);
  const remove = async (deleteFiles: boolean) => {
    setDeleting(true);
    const result = await deleteBot({ environmentId, input: { botId: bot.id, deleteFiles } });
    setDeleting(false);
    if (result._tag === "Success") navigation.dispatch(StackActions.popToTop());
    else alertBotFailure(gt`Could not delete the bot`, result, m);
  };
  return (
    <ListActionRow
      icon="trash"
      label={gt`Delete bot`}
      tone="danger"
      disabled={props.disabled}
      loading={deleting}
      onPress={() =>
        Dialog.alert(
          gt`Delete ${{ name: bot.name }}?`,
          gt`Its routines go too, and its chat is archived.`,
          [
            { text: gt`Cancel`, style: "cancel" },
            {
              text: gt`Delete, keep its files and memory`,
              style: "destructive",
              onPress: () => void remove(false),
            },
            {
              text: gt`Delete with its files and memory`,
              style: "destructive",
              onPress: () => void remove(true),
            },
          ],
        )
      }
    />
  );
}

/** How many runs a day the bot may start itself, typed at the end of its row. */
function DailyCapField(props: {
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly disabled: boolean;
}) {
  const gt = useGT();
  return (
    <View className="min-h-14 flex-row items-center gap-3 px-4 py-1.5">
      <Text className="min-w-0 flex-1 text-base text-foreground">{gt`Most runs per day`}</Text>
      <TextInput
        accessibilityLabel={gt`Most runs per day`}
        value={props.value}
        onChangeText={props.onChange}
        keyboardType="number-pad"
        placeholder={gt`No limit`}
        readOnly={props.disabled}
        className="min-h-11 min-w-20 text-right font-sans text-base text-foreground"
      />
    </View>
  );
}

/** The highest reasoning the bot may switch itself to; it starts at the model's default. */
function ReasoningLimitField(props: {
  readonly value: BotReasoningLevel;
  readonly onChange: (value: BotReasoningLevel) => void;
  readonly disabled: boolean;
}) {
  const gt = useGT();
  const labels: Record<BotReasoningLevel, string> = {
    low: gt({ context: "reasoning effort" })`Low`,
    medium: gt({ context: "reasoning effort" })`Medium`,
    high: gt({ context: "reasoning effort" })`High`,
    xhigh: gt({ context: "reasoning effort" })`Extra High`,
  };
  return (
    <View className="gap-2 px-4 py-3">
      <Text className="text-sm text-foreground-muted">{gt`How hard it thinks`}</Text>
      <View className="flex-row flex-wrap gap-2">
        {BOT_REASONING_LEVELS.map((level) => (
          <Chip
            key={level}
            size="small"
            label={labels[level]}
            selected={props.value === level}
            disabled={props.disabled}
            onPress={() => props.onChange(level)}
          />
        ))}
      </View>
    </View>
  );
}
