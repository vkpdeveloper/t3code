import { useAtomValue } from "@effect/atom-react";
import { parseBotDailyRunCap } from "@t3tools/client-runtime/bots";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotReasoningLevel,
} from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { useRef, useState } from "react";
import {
  StackActions,
  type StackNavigationProp,
  useNavigation,
  useRoute,
} from "nitro-ui-navigation";
import { Text, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import { useBotCare } from "../../state/botStatus.ts";
import { botPetEnvironment, type EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import {
  composerSettingsAtom,
  environmentThreadShells,
  selectThreadModel,
} from "../../state/threads.ts";
import { ActivityIndicator } from "../../ui/ActivityIndicator.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { showAlert } from "../../ui/uikit.ts";
import { ToggleRow } from "../settings/controls.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import { BotMachineRow, BotModelRow, BotPetGrid, BotTextField } from "./BotFormFields.tsx";
import { BotPage } from "./BotPage.tsx";
import { useBotEnvironments } from "./botPresence.ts";
import { useRouteBot } from "./botRoutes.ts";
import { BotTimeRow } from "./BotTimeRow.tsx";
import { BotVoiceField } from "./BotVoiceField.tsx";
import { usePickStartedPet } from "./petSprites.ts";
import { useBotChanges, useTypedSetting } from "./useBotChanges.ts";

type BotSettings = ReturnType<typeof useBotChanges>;

export function BotSettingsScreen() {
  const m = useMessages();
  const params = useRoute().params as BotRouteParams;
  const entry = useRouteBot(params);
  return entry === null ? (
    <BotPage params={params} title={() => m(msg("Settings"))}>
      {() => null}
    </BotPage>
  ) : (
    <BotSettingsPage key={`${entry.environmentId}:${entry.bot.id}`} params={params} entry={entry} />
  );
}

/** Around the page and not inside it: a lazy page's groups must be its own children. */
function BotSettingsPage(props: {
  readonly params: BotRouteParams;
  readonly entry: EnvironmentBot;
}) {
  const { entry } = props;
  const { environmentId } = entry;
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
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
  const groups = (
    <>
      <IdentityFields key="identity" settings={settings} disabled={!canChange} />
      <GroupedSection key="pet" title={m(msg("Pet"))}>
        <BotPetGrid
          environmentId={environmentId}
          value={bot.pet}
          onChange={(pet) => {
            if (pet !== bot.pet) void save({ pet });
          }}
          disabled={!canChange}
        />
        <GroupedRow
          title={m(msg("Add your own pet"))}
          chevron={canAddPet}
          disabled={!canAddPet}
          onPress={() => navigation.push("BotAddPet", { environmentId })}
        />
        <GroupedRow
          title={m(msg("Teach a motion"))}
          chevron={canTeach}
          disabled={!canTeach}
          onPress={() => navigation.push("BotTeachMotion", { environmentId, petId: bot.pet })}
        />
      </GroupedSection>
      <GroupedSection key="chat" title={m(msg("Chat"))}>
        <ChatModelRow entry={entry} disabled={!canChange} />
      </GroupedSection>
      <AloneFields
        key="alone"
        environmentId={environmentId}
        settings={settings}
        disabled={!canChange}
      />
      <GroupedSection
        key="watching"
        title={m(msg({ context: "a bot following sessions" })`Watching`)}
      >
        <ToggleRow
          title={m(msg("Follow every session on this machine"))}
          value={bot.watchAll !== "off"}
          onChange={(on) => void save({ watchAll: on ? "machine" : "off" })}
          disabled={!canChange}
        />
      </GroupedSection>
      {care ? <QuietHours key="quiet" settings={settings} disabled={!canChange} /> : null}
      <GroupedSection key="machine">
        {machine === undefined ? null : <BotMachineRow value={machine} />}
        <DeleteRow entry={entry} disabled={!canChange} />
      </GroupedSection>
    </>
  );
  return (
    <BotPage params={props.params} title={() => m(msg("Settings"))} lazy>
      {() => groups}
    </BotPage>
  );
}

function IdentityFields(props: { readonly settings: BotSettings; readonly disabled: boolean }) {
  const { bot, send } = props.settings;
  const m = useMessages();
  const name = useTypedSetting(bot.name, async (text) => {
    const next = text.trim();
    if (next === "") return m(msg("A bot needs a name."));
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
    <GroupedSection problem={problem ?? undefined}>
      <BotTextField
        label={m(msg("Name"))}
        value={name.value}
        onChange={name.change}
        maxLength={BOT_NAME_MAX_LENGTH}
        disabled={props.disabled}
      />
      <BotTextField
        label={m(msg("What it does"))}
        value={instructions.value}
        onChange={instructions.change}
        maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
        multiline
        disabled={props.disabled}
      />
      <BotVoiceField value={voice.value} onChange={voice.change} disabled={props.disabled} />
      <BotTextField
        label={m(msg("Things it must not do"))}
        value={antiJobs.value}
        onChange={antiJobs.change}
        maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
        multiline
        disabled={props.disabled}
      />
    </GroupedSection>
  );
}

function ChatModelRow(props: { readonly entry: EnvironmentBot; readonly disabled: boolean }) {
  const { bot, environmentId } = props.entry;
  const m = useMessages();
  const thread = { environmentId, threadId: bot.threadId };
  // A pick on another provider waits in the composer for the next message.
  const picked = useAtomValue(composerSettingsAtom(thread), (current) => current.modelSelection);
  const current = useAtomValue(
    environmentThreadShells.threadShellAtom(thread),
    (shell) => shell?.modelSelection,
  );
  return (
    <BotModelRow
      label={m(msg("Model"))}
      environmentId={environmentId}
      projectId={bot.projectId}
      value={picked ?? current ?? bot.modelSelection}
      onChange={(model) => selectThreadModel(thread, model)}
      disabled={props.disabled}
    />
  );
}

function AloneFields(props: {
  readonly environmentId: EnvironmentBot["environmentId"];
  readonly settings: BotSettings;
  readonly disabled: boolean;
}) {
  const { bot, send, save } = props.settings;
  const m = useMessages();
  const cap = useTypedSetting(
    bot.dailyRunCap === null ? "" : String(bot.dailyRunCap),
    async (text) => {
      const parsed = parseBotDailyRunCap(text);
      if (!parsed.valid) return m(msg("Use a whole number from 1 to 1000, or leave it empty."));
      return parsed.value === bot.dailyRunCap ? null : send({ dailyRunCap: parsed.value });
    },
  );
  return (
    <GroupedSection title={m(msg("When it works alone"))} problem={cap.problem ?? undefined}>
      <BotModelRow
        label={m(msg("Model"))}
        environmentId={props.environmentId}
        projectId={bot.projectId}
        value={bot.routineModelSelection}
        onChange={(model) => void save({ routineModelSelection: model })}
        noneLabel={m(msg("Same as chat"))}
        disabled={props.disabled}
      />
      {bot.routineModelSelection === null ? null : (
        <GroupedRow
          title={m(msg("Use the chat's model"))}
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
      <ToggleRow
        title={m(msg("Keeps the whole chat in mind"))}
        value={bot.rememberWholeConversation}
        onChange={(on) => void save({ rememberWholeConversation: on })}
        disabled={props.disabled}
      />
    </GroupedSection>
  );
}

const DEFAULT_QUIET_HOURS = { from: "22:00", to: "07:00" };

function QuietHours(props: { readonly settings: BotSettings; readonly disabled: boolean }) {
  const { bot, save } = props.settings;
  const m = useMessages();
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
    <GroupedSection footer={m(msg("Only what needs you notifies you then."))}>
      <ToggleRow
        title={m(msg("Quiet hours"))}
        value={quiet !== null}
        onChange={(on) => (on ? set(DEFAULT_QUIET_HOURS) : void save({ quietHours: null }))}
        disabled={props.disabled}
      />
      {quiet === null ? null : (
        <>
          <BotTimeRow
            label={m(msg({ context: "start of a time span" })`From`)}
            value={quiet.from}
            disabled={props.disabled}
            onChange={(from) => set({ ...quiet, from })}
          />
          <BotTimeRow
            label={m(msg({ context: "end of a time span" })`To`)}
            value={quiet.to}
            disabled={props.disabled}
            onChange={(to) => set({ ...quiet, to })}
          />
        </>
      )}
    </GroupedSection>
  );
}

function DeleteRow(props: { readonly entry: EnvironmentBot; readonly disabled: boolean }) {
  const { bot, environmentId } = props.entry;
  const m = useMessages();
  const theme = useTheme();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const [deleting, setDeleting] = useState(false);
  const remove = async () => {
    const choice = await showAlert(
      m(msg`Delete ${{ name: bot.name }}?`),
      m(msg("Its routines go too, and its chat is archived.")),
      [
        { title: m(msg("Cancel")), style: "cancel" },
        { title: m(msg("Delete, keep its files and memory")), style: "destructive" },
        { title: m(msg("Delete with its files and memory")), style: "destructive" },
      ],
    );
    if (choice !== 1 && choice !== 2) return;
    setDeleting(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteBot, {
      environmentId,
      input: { botId: bot.id, deleteFiles: choice === 2 },
    });
    setDeleting(false);
    if (result._tag === "Success") navigation.dispatch(StackActions.popToTop());
    else alertBotFailure(m(msg("Could not delete the bot")), result, m);
  };
  return (
    <GroupedRow
      icon="trash"
      title={m(msg("Delete bot"))}
      tint={theme.danger}
      disabled={props.disabled || deleting}
      accessory={deleting ? <ActivityIndicator /> : undefined}
      onPress={() => void remove()}
    />
  );
}

/** How many runs a day the bot may start itself, typed at the end of its row. */
function DailyCapField(props: {
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly disabled: boolean;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const input = useRef<TextInputRef>(null);
  return (
    <Pressable
      disabled={props.disabled}
      onPress={() => input.current?.focus()}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 12,
        minHeight: rem(3.5),
        paddingLeft: rem(1),
        paddingRight: rem(1),
      }}
    >
      <Text
        fontSize={size("body")}
        color={theme.foreground}
        numberOfLines={0}
        layout={{ flex: 1, minWidth: 0 }}
      >
        {m(msg("Most runs per day"))}
      </Text>
      <TextInput
        ref={input}
        defaultValue={props.value}
        placeholder={m(msg("No limit"))}
        onTextChanged={(change) => props.onChange(change.text)}
        // Nitro has no number keyboard, so anything but digits is left out as it is typed.
        onBeforeTextChange={(edit) =>
          props.disabled ? edit.text : edit.proposedText.replace(/\D/gu, "")
        }
        // As wide as its text, which keeps it at the end of the row.
        layout={{ height: MIN_TOUCH_TARGET, minWidth: 24, maxWidth: "50%" }}
        // A background of its own replaces Android's underline.
        style={{ background: theme.screenClear }}
      />
    </Pressable>
  );
}

/** The highest reasoning the bot may switch itself to; it starts at the model's default. */
function ReasoningLimitField(props: {
  readonly value: BotReasoningLevel;
  readonly onChange: (value: BotReasoningLevel) => void;
  readonly disabled: boolean;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const labels: Record<BotReasoningLevel, string> = {
    low: m(msg({ context: "reasoning effort" })`Low`),
    medium: m(msg({ context: "reasoning effort" })`Medium`),
    high: m(msg({ context: "reasoning effort" })`High`),
    xhigh: m(msg({ context: "reasoning effort" })`Extra High`),
  };
  return (
    <View
      layout={{
        gap: 8,
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingTop: rem(0.75),
        paddingBottom: rem(0.75),
      }}
    >
      <Text fontSize={size("footnote")} color={theme.muted}>
        {m(msg("How hard it thinks"))}
      </Text>
      <View layout={CHIP_ROW_LAYOUT}>
        {BOT_REASONING_LEVELS.map((level) => (
          <BotFormChip
            key={level}
            small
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
