import { useAtomValue } from "@effect/atom-react";
import {
  DEFAULT_MORNING_BRIEF_TIME,
  localMorningBrief,
  parseBotDailyRunCap,
} from "@t3tools/client-runtime/bots";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { runAtomCommand, squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotReasoningLevel,
  type BotVoice,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import { msg } from "gt-i18n";
import { useRef, useState } from "react";
import {
  StackActions,
  type StackNavigationProp,
  useNavigation,
  useRoute,
} from "nitro-ui-navigation";
import { Text, TextInput, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import { botPetEnvironment, type EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { ActivityIndicator } from "../../ui/ActivityIndicator.tsx";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { alert, confirm, showAlert } from "../../ui/uikit.ts";
import { ToggleRow } from "../settings/controls.tsx";
import { formatTime } from "../settings/scheduledTaskForm.ts";
import { alertBotFailure } from "./botFailureAlert.ts";
import { useBotFormBack } from "./botFormBack.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  BotValueRow,
  useBotModelDraft,
} from "./BotFormFields.tsx";
import { BotPage } from "./BotPage.tsx";
import { useBotEnvironments } from "./botPresence.ts";
import { useRouteBot } from "./botRoutes.ts";
import { BotVoiceField } from "./BotVoiceField.tsx";
import { usePickStartedPet } from "./petSprites.ts";
import { useClearBotChat } from "./useClearBotChat.ts";

export function BotSettingsScreen() {
  const m = useMessages();
  const params = useRoute().params as BotRouteParams;
  const entry = useRouteBot(params);
  // The form draws the page, so its Save can sit in the bar too.
  return entry === null ? (
    <BotPage params={params} title={() => m(msg("Settings"))}>
      {() => null}
    </BotPage>
  ) : (
    <BotSettingsForm key={`${entry.environmentId}:${entry.bot.id}`} params={params} entry={entry} />
  );
}

function BotSettingsForm(props: {
  readonly params: BotRouteParams;
  readonly entry: EnvironmentBot;
}) {
  const m = useMessages();
  const theme = useTheme();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const { bot, environmentId } = props.entry;
  const [name, setName] = useState(bot.name);
  const [pet, setPet] = useState<BotPetId>(bot.pet);
  usePickStartedPet(environmentId, setPet);
  const [instructions, setInstructions] = useState(bot.instructions);
  const [antiJobs, setAntiJobs] = useState(bot.antiJobs);
  const [voice, setVoice] = useState<BotVoice | null>(bot.voice);
  const [reasoningLimit, setReasoningLimit] = useState<BotReasoningLevel>(bot.reasoningLimit);
  const { value: routineModel, set: setRoutineModel } = useBotModelDraft(bot.routineModelSelection);
  const machine = useBotEnvironments().find(
    (environment) => environment.environmentId === environmentId,
  );
  const [dailyCap, setDailyCap] = useState(bot.dailyRunCap === null ? "" : String(bot.dailyRunCap));
  const [rememberWholeConversation, setRememberWholeConversation] = useState(
    bot.rememberWholeConversation,
  );
  const [watchAll, setWatchAll] = useState(bot.watchAll !== "off");
  const [briefTime, setBriefTime] = useState(bot.morningBrief?.time ?? null);
  const [briefPickerOpen, setBriefPickerOpen] = useState(false);
  const brief = briefTime === null ? null : localMorningBrief(briefTime);
  const briefChanged =
    (briefTime === null ? null : (brief?.time ?? briefTime)) !== (bot.morningBrief?.time ?? null);
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [saving, setSaving] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const busy = saving || clearing || deleting;
  const leaving = useRef(false);
  const { canClear, clear } = useClearBotChat(props.entry);
  const canOperate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const canAddPet = useAtomValue(botPetEnvironment.create.permissionAtom(environmentId));
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const cap = parseBotDailyRunCap(dailyCap);
  const dirty =
    name.trim() !== bot.name ||
    pet !== bot.pet ||
    instructions.trim() !== bot.instructions ||
    antiJobs.trim() !== bot.antiJobs ||
    JSON.stringify(voice) !== JSON.stringify(bot.voice) ||
    reasoningLimit !== bot.reasoningLimit ||
    JSON.stringify(routineModel) !== JSON.stringify(bot.routineModelSelection) ||
    (cap.valid ? cap.value : NaN) !== bot.dailyRunCap ||
    rememberWholeConversation !== bot.rememberWholeConversation ||
    watchAll !== (bot.watchAll !== "off") ||
    briefChanged;
  const canSave = canOperate && dirty && !busy && name.trim() !== "" && cap.valid;

  useBotFormBack(dirty, ({ leave }) => {
    if (leaving.current) return false;
    void showAlert(m(msg("Discard changes?")), m(msg("Your changes to this bot are not saved.")), [
      { title: m(msg("Keep editing")), style: "cancel" },
      { title: m(msg("Discard changes")), style: "destructive" },
    ]).then((choice) => {
      if (choice !== 1) return;
      leaving.current = true;
      leave();
    });
    return true;
  });

  const save = async () => {
    if (!canSave || !cap.valid) return;
    setSaving(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
      environmentId,
      input: {
        botId: bot.id,
        name: name.trim(),
        pet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        voice,
        reasoningLimit,
        routineModelSelection: routineModel,
        dailyRunCap: cap.value,
        rememberWholeConversation,
        watchAll: watchAll ? "machine" : "off",
        // Sent only when changed, so saving keeps the time zone it was set in.
        ...(briefChanged ? { morningBrief: brief } : {}),
      },
    });
    setSaving(false);
    if (result._tag !== "Success") {
      // Such as a name another bot already has; the form keeps the edits.
      alert(
        m(msg("Could not save the bot")),
        errorDisplayMessage(squashAtomCommandFailure(result), m) ?? "",
      );
      return;
    }
    leaving.current = true;
    if (navigation.canGoBack()) navigation.goBack();
  };

  // Back to the bot's chat when it is underneath, so the fresh start is what the user sees.
  const leaveAfterClear = () => {
    if (!navigation.isFocused()) return;
    const { index, routes } = navigation.getState();
    const chat = routes.findLastIndex(
      (route) =>
        route.name === "Thread" &&
        route.params !== undefined &&
        "threadId" in route.params &&
        route.params.threadId === bot.threadId,
    );
    if (chat >= 0 && chat < index) navigation.dispatch(StackActions.pop(index - chat));
    else if (navigation.canGoBack()) navigation.goBack();
  };

  const clearChat = async () => {
    setClearing(true);
    const cleared = await clear();
    setClearing(false);
    if (cleared) leaveAfterClear();
  };

  const remove = async () => {
    const confirmed = await confirm({
      title: m(msg`Delete ${{ name: bot.name }}?`),
      message: deleteFiles
        ? m(msg("Its routines go too, and its files and memory are deleted. Its chat is archived."))
        : m(
            msg(
              "Its routines go too. Its files and memory stay on the machine. Its chat is archived.",
            ),
          ),
      confirmText: m(msg("Delete bot")),
      destructive: true,
    });
    if (!confirmed) return;
    setDeleting(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteBot, {
      environmentId,
      input: { botId: bot.id, deleteFiles },
    });
    setDeleting(false);
    if (result._tag !== "Success") {
      alertBotFailure(m(msg("Could not delete the bot")), result, m);
      return;
    }
    leaving.current = true;
    navigation.dispatch(StackActions.popToTop());
  };

  const fields = (
    <>
      <GroupedSection key="identity">
        <BotTextField
          label={m(msg("Name"))}
          value={name}
          onChange={setName}
          maxLength={BOT_NAME_MAX_LENGTH}
          disabled={!canOperate}
        />
        {machine === undefined ? null : <BotMachineRow value={machine} />}
      </GroupedSection>
      <GroupedSection key="pet" title={m(msg("Pet"))}>
        <BotPetGrid
          environmentId={environmentId}
          value={pet}
          onChange={setPet}
          disabled={!canOperate}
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
          onPress={() => navigation.push("BotTeachMotion", { environmentId, petId: pet })}
        />
      </GroupedSection>
      <GroupedSection key="behaviour">
        <BotTextField
          label={m(msg("Instructions"))}
          value={instructions}
          onChange={setInstructions}
          maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
          placeholder={m(msg("Its one job"))}
          multiline
          disabled={!canOperate}
        />
        <BotVoiceField value={voice} onChange={setVoice} disabled={!canOperate} />
        <BotTextField
          label={m(msg("Things it must not do"))}
          value={antiJobs}
          onChange={setAntiJobs}
          maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
          multiline
          disabled={!canOperate}
        />
        <ReasoningLimitField
          value={reasoningLimit}
          onChange={setReasoningLimit}
          disabled={!canOperate}
        />
      </GroupedSection>
      <GroupedSection
        key="unwatched"
        title={m(msg("When nobody is watching"))}
        {...(cap.valid
          ? {}
          : { footer: m(msg("Use a whole number from 1 to 1000, or leave it empty.")) })}
      >
        <BotModelRow
          label={m(msg("Model"))}
          environmentId={environmentId}
          projectId={bot.projectId}
          value={routineModel}
          onChange={setRoutineModel}
          noneLabel={m(msg("Same as the chat"))}
          disabled={!canOperate}
        />
        {routineModel === null ? null : (
          <GroupedRow
            title={m(msg("Use the chat's model"))}
            disabled={!canOperate}
            onPress={() => setRoutineModel(null)}
          />
        )}
        <DailyCapField value={dailyCap} onChange={setDailyCap} disabled={!canOperate} />
        <ToggleRow
          title={m(msg("Remember the whole conversation on its own runs"))}
          value={rememberWholeConversation}
          onChange={setRememberWholeConversation}
          disabled={!canOperate}
        />
        <ToggleRow
          title={m(msg("Watch all sessions on this machine"))}
          value={watchAll}
          onChange={setWatchAll}
          disabled={!canOperate}
        />
      </GroupedSection>
      <GroupedSection key="brief">
        <ToggleRow
          title={m(msg("Morning brief"))}
          value={briefTime !== null}
          onChange={(on) => {
            setBriefPickerOpen(false);
            setBriefTime(on ? DEFAULT_MORNING_BRIEF_TIME : null);
          }}
          disabled={!canOperate}
        />
        {briefTime === null ? null : (
          <>
            <BotValueRow
              label={m(msg("Time"))}
              value={formatTime(briefTime)}
              chevron={briefPickerOpen ? "down" : "right"}
              disabled={!canOperate}
              onPress={() => setBriefPickerOpen((open) => !open)}
            />
            {briefPickerOpen && canOperate ? (
              <BriefTimePicker value={briefTime} onChange={setBriefTime} />
            ) : null}
          </>
        )}
      </GroupedSection>
      <Button
        key="save"
        label={m(msg("Save"))}
        tone="primary"
        fullWidth
        disabled={!canSave && !saving}
        loading={saving}
        onPress={() => void save()}
      />
      <GroupedSection key="clear">
        <GroupedRow
          title={m(msg("Clear chat"))}
          tint={theme.danger}
          disabled={!canClear || busy}
          accessory={clearing ? <ActivityIndicator /> : undefined}
          onPress={() => void clearChat()}
        />
      </GroupedSection>
      <GroupedSection key="delete" title={m(msg("Delete"))}>
        <ToggleRow
          title={m(msg("Also delete its files and memory"))}
          value={deleteFiles}
          onChange={setDeleteFiles}
          disabled={!canOperate}
        />
        <GroupedRow
          icon="trash"
          title={m(msg("Delete bot"))}
          tint={theme.danger}
          disabled={!canOperate || busy}
          accessory={deleting ? <ActivityIndicator /> : undefined}
          onPress={() => void remove()}
        />
      </GroupedSection>
    </>
  );

  return (
    <BotPage
      params={props.params}
      title={() => m(msg("Settings"))}
      lazy
      actions={() => ({
        // The bar's buttons cannot be dimmed, so Save is there only while there is something to save.
        items: canSave ? [{ id: "save", title: m(msg("Save")), systemImage: "checkmark" }] : [],
        onSelect: () => void save(),
      })}
    >
      {() => fields}
    </BotPage>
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
        {m(msg("Runs per day"))}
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
        layout={{ height: 44, minWidth: 24, maxWidth: "50%" }}
      />
    </Pressable>
  );
}

const HOURS = Array.from({ length: 24 }, (_, hour) => hour);
const MINUTES = Array.from({ length: 60 }, (_, minute) => minute);
const twoDigits = (value: number) => String(value).padStart(2, "0");

// The hour alone, as the reader's clock writes it: "8 AM" or "08".
const formatHour = (hour: number) =>
  new Date(Date.UTC(2000, 0, 1, hour)).toLocaleTimeString([], {
    hour: "numeric",
    timeZone: "UTC",
  });

/** Nitro's native picker always asks for a date too, so the hour and the minute are two menus. */
function BriefTimePicker(props: {
  readonly value: string;
  readonly onChange: (time: string) => void;
}) {
  const m = useMessages();
  const [hour = 8, minute = 0] = props.value.split(":").map(Number);
  const set = (nextHour: number, nextMinute: number) =>
    props.onChange(`${twoDigits(nextHour)}:${twoDigits(nextMinute)}`);
  const title = m(msg("Time"));
  return (
    <View
      layout={{
        flexDirection: "row",
        justifyContent: "flex-end",
        gap: 8,
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingBottom: rem(0.75),
      }}
    >
      <TimeMenu
        title={title}
        value={formatHour(hour)}
        items={HOURS.map((choice) => ({
          id: String(choice),
          title: formatHour(choice),
          on: choice === hour,
        }))}
        onSelect={(id) => set(Number(id), minute)}
      />
      <TimeMenu
        title={title}
        value={twoDigits(minute)}
        items={MINUTES.map((choice) => ({
          id: String(choice),
          title: twoDigits(choice),
          on: choice === minute,
        }))}
        onSelect={(id) => set(hour, Number(id))}
      />
    </View>
  );
}

function TimeMenu(props: {
  readonly title: string;
  readonly value: string;
  readonly items: ReadonlyArray<{
    readonly id: string;
    readonly title: string;
    readonly on: boolean;
  }>;
  readonly onSelect: (id: string) => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 6,
        minHeight: 44,
        paddingLeft: 14,
        paddingRight: 12,
      }}
      style={{ background: theme.subtle, cornerRadius: 12 }}
    >
      <Text fontSize={size("body")} color={theme.foreground} numberOfLines={1}>
        {props.value}
      </Text>
      <Icon name="chevron.up.chevron.down" size={12} color={theme.chevron} />
      <MenuOverlay
        accessibilityTitle={`${props.title}, ${props.value}`}
        items={props.items.map((item) => ({ ...item, group: "" }))}
        onSelect={props.onSelect}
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
        {m(msg("Reasoning limit"))}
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
