import { useAtomValue } from "@effect/atom-react";
import {
  DEFAULT_MORNING_BRIEF_TIME,
  localMorningBrief,
  parseBotDailyRunCap,
} from "@t3tools/client-runtime/bots";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import {
  StackActions,
  useNavigation,
  usePreventRemove,
  type StaticScreenProps,
} from "@react-navigation/native";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotPetId,
  type BotReasoningLevel,
  type BotVoice,
} from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react-native";
import { useRef, useState } from "react";
import { View } from "react-native";

import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import * as Dialog from "../../components/ui/Dialog";
import { ListActionRow } from "../../components/ui/ListActionRow";
import { ListSection } from "../../components/ui/ListSection";
import { ListToggleRow } from "../../components/ui/ListToggleRow";
import { NavigationRow } from "../../components/ui/NavigationRow";
import { botPetEnvironment, type EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  useBotModelDraft,
} from "./BotFormFields";
import { alertBotFailure } from "./botFailureAlert";
import { BotVoiceField } from "./BotVoiceField";
import { BotPage } from "./BotPage";
import { useBotEnvironments } from "./botPresence";
import type { BotRouteParams } from "./botRoutes";
import { usePickStartedPet } from "./petSprites";

export function BotSettingsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Settings`}>
      {(entry) => <BotSettingsForm key={`${entry.environmentId}:${entry.bot.id}`} entry={entry} />}
    </BotPage>
  );
}

function BotSettingsForm(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const navigation = useNavigation();
  const { bot, environmentId } = props.entry;
  const [name, setName] = useState(bot.name);
  const [pet, setPet] = useState<BotPetId>(bot.pet);
  usePickStartedPet(environmentId, setPet);
  const [instructions, setInstructions] = useState(bot.instructions);
  const [antiJobs, setAntiJobs] = useState(bot.antiJobs);
  const [voice, setVoice] = useState<BotVoice | null>(bot.voice);
  const [reasoningLimit, setReasoningLimit] = useState<BotReasoningLevel>(bot.reasoningLimit);
  const { value: routineModel, set: setRoutineModel } = useBotModelDraft(
    `settings:${environmentId}:${bot.id}`,
    bot.routineModelSelection,
  );
  const machine = useBotEnvironments().find(
    (environment) => environment.environmentId === environmentId,
  );
  const [dailyCap, setDailyCap] = useState(bot.dailyRunCap === null ? "" : String(bot.dailyRunCap));
  const [rememberWholeConversation, setRememberWholeConversation] = useState(
    bot.rememberWholeConversation,
  );
  const [watchAll, setWatchAll] = useState(bot.watchAll !== "off");
  const [briefTime, setBriefTime] = useState(bot.morningBrief?.time ?? null);
  const brief = briefTime === null ? null : localMorningBrief(briefTime);
  const briefValid = briefTime === null || brief !== null;
  const briefChanged =
    (briefTime === null ? null : (brief?.time ?? briefTime)) !== (bot.morningBrief?.time ?? null);
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [saving, setSaving] = useState(false);
  const leaving = useRef(false);
  const m = useMessages();
  const updateBot = useAtomCommand(serverEnvironment.updateBot, "bot settings save");
  const deleteBot = useAtomCommand(serverEnvironment.deleteBot, "bot delete");
  const clearChat = useAtomCommand(serverEnvironment.clearBotChat, "bot clear chat");
  const canClearChat = useAtomValue(serverEnvironment.clearBotChat.permissionAtom(environmentId));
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
  const canSave = canOperate && dirty && !saving && name.trim() !== "" && cap.valid && briefValid;

  usePreventRemove(dirty, ({ data }) => {
    if (leaving.current) {
      navigation.dispatch(data.action);
      return;
    }
    Dialog.alert(gt`Discard changes?`, gt`Your changes to this bot are not saved.`, [
      { text: gt`Keep editing`, style: "cancel" },
      {
        text: gt`Discard changes`,
        style: "destructive",
        onPress: () => {
          leaving.current = true;
          navigation.dispatch(data.action);
        },
      },
    ]);
  });

  const save = async () => {
    if (!canSave || !cap.valid) return;
    setSaving(true);
    const result = await updateBot({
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
      Dialog.alert(
        gt`Could not save the bot`,
        errorDisplayMessage(squashAtomCommandFailure(result), m) ?? undefined,
      );
      return;
    }
    leaving.current = true;
    if (navigation.canGoBack()) navigation.goBack();
  };

  const clear = () =>
    Dialog.confirm({
      title: gt`Clear ${{ name: bot.name }}'s chat?`,
      message: gt`The whole conversation is deleted and it starts fresh. Its settings, routines, files and memory stay.`,
      confirmText: gt`Clear chat`,
      destructive: true,
      onConfirm: () => {
        void (async () => {
          setSaving(true);
          const result = await clearChat({ environmentId, input: { botId: bot.id } });
          setSaving(false);
          if (result._tag !== "Success") alertBotFailure(gt`Could not clear the chat`, result, m);
        })();
      },
    });

  const remove = () =>
    Dialog.confirm({
      title: gt`Delete ${{ name: bot.name }}?`,
      message: deleteFiles
        ? gt`Its routines go too, and its files and memory are deleted. Its chat is archived.`
        : gt`Its routines go too. Its files and memory stay on the machine. Its chat is archived.`,
      confirmText: gt`Delete bot`,
      destructive: true,
      onConfirm: () => {
        void (async () => {
          setSaving(true);
          const result = await deleteBot({ environmentId, input: { botId: bot.id, deleteFiles } });
          setSaving(false);
          if (result._tag !== "Success") {
            alertBotFailure(gt`Could not delete the bot`, result, m);
            return;
          }
          leaving.current = true;
          navigation.dispatch(StackActions.popToTop());
        })();
      },
    });

  return (
    <>
      <ListSection>
        <BotTextField
          label={gt`Name`}
          value={name}
          onChange={setName}
          maxLength={BOT_NAME_MAX_LENGTH}
          disabled={!canOperate}
        />
        {machine === undefined ? null : <BotMachineRow value={machine} borderTop />}
      </ListSection>
      <ListSection title={gt`Pet`}>
        <BotPetGrid
          environmentId={environmentId}
          value={pet}
          onChange={setPet}
          disabled={!canOperate}
        />
        <NavigationRow
          title={gt`Add your own pet`}
          className="border-t border-border-subtle bg-grouped-card"
          disabled={!canAddPet}
          onPress={() => navigation.navigate("BotAddPet", { environmentId: String(environmentId) })}
        />
        <NavigationRow
          title={gt`Teach a motion`}
          className="border-t border-border-subtle bg-grouped-card"
          disabled={!canTeach}
          onPress={() =>
            navigation.navigate("BotTeachMotion", {
              environmentId: String(environmentId),
              petId: String(pet),
            })
          }
        />
      </ListSection>
      <ListSection>
        <BotTextField
          label={gt`Instructions`}
          value={instructions}
          onChange={setInstructions}
          maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
          placeholder={gt`Its one job`}
          multiline
          disabled={!canOperate}
        />
        <BotVoiceField value={voice} onChange={setVoice} disabled={!canOperate} borderTop />
        <BotTextField
          label={gt`Things it must not do`}
          value={antiJobs}
          onChange={setAntiJobs}
          maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
          multiline
          disabled={!canOperate}
          borderTop
        />
        <ReasoningLimitField
          value={reasoningLimit}
          onChange={setReasoningLimit}
          disabled={!canOperate}
        />
      </ListSection>
      <ListSection
        title={gt`When nobody is watching`}
        footer={cap.valid ? undefined : gt`Use a whole number from 1 to 1000, or leave it empty.`}
      >
        <BotModelRow
          label={gt`Model`}
          environmentId={environmentId}
          projectId={bot.projectId}
          draftKey={`settings:${environmentId}:${bot.id}`}
          value={routineModel}
          noneLabel={gt`Same as the chat`}
          disabled={!canOperate}
        />
        {routineModel === null ? null : (
          <View className="border-t border-border-subtle">
            <ListActionRow
              label={gt`Use the chat's model`}
              disabled={!canOperate}
              onPress={() => setRoutineModel(null)}
            />
          </View>
        )}
        <View className="min-h-14 flex-row items-center gap-3 border-t border-border-subtle px-4 py-3">
          <Text className="min-w-0 flex-1 text-base text-foreground">{gt`Runs per day`}</Text>
          <TextInput
            accessibilityLabel={gt`Runs per day`}
            value={dailyCap}
            onChangeText={setDailyCap}
            keyboardType="number-pad"
            placeholder={gt`No limit`}
            readOnly={!canOperate}
            className="min-w-20 text-right font-sans text-base text-foreground"
          />
        </View>
        <View className="border-t border-border-subtle">
          <ListToggleRow
            label={gt`Remember the whole conversation on its own runs`}
            value={rememberWholeConversation}
            onValueChange={setRememberWholeConversation}
            disabled={!canOperate}
          />
        </View>
        <View className="border-t border-border-subtle">
          <ListToggleRow
            label={gt`Watch all sessions on this machine`}
            value={watchAll}
            onValueChange={setWatchAll}
            disabled={!canOperate}
          />
        </View>
      </ListSection>
      <ListSection footer={briefValid ? undefined : gt`Use a time like 08:00.`}>
        <ListToggleRow
          label={gt`Morning brief`}
          value={briefTime !== null}
          onValueChange={(on) => setBriefTime(on ? DEFAULT_MORNING_BRIEF_TIME : null)}
          disabled={!canOperate}
        />
        {briefTime === null ? null : (
          <View className="min-h-14 flex-row items-center gap-3 border-t border-border-subtle px-4 py-3">
            <Text className="min-w-0 flex-1 text-base text-foreground">{gt`Time`}</Text>
            <TextInput
              accessibilityLabel={gt`Morning brief time`}
              value={briefTime}
              onChangeText={setBriefTime}
              keyboardType="numbers-and-punctuation"
              placeholder={DEFAULT_MORNING_BRIEF_TIME}
              readOnly={!canOperate}
              className="min-w-20 text-right font-sans text-base text-foreground"
            />
          </View>
        )}
      </ListSection>
      <Button
        label={gt`Save`}
        tone="primary"
        fullWidth
        disabled={!canSave}
        loading={saving}
        onPress={() => void save()}
      />
      <ListSection>
        <ListActionRow
          label={gt`Clear chat`}
          tone="danger"
          disabled={!canClearChat || saving}
          onPress={clear}
        />
      </ListSection>
      <ListSection title={gt`Delete`}>
        <ListToggleRow
          label={gt`Also delete its files and memory`}
          value={deleteFiles}
          onValueChange={setDeleteFiles}
          disabled={!canOperate}
        />
        <View className="border-t border-border-subtle">
          <ListActionRow
            icon="trash"
            label={gt`Delete bot`}
            tone="danger"
            disabled={!canOperate || saving}
            onPress={remove}
          />
        </View>
      </ListSection>
    </>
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
    <View className="gap-2 border-t border-border-subtle px-4 py-3">
      <Text className="text-sm text-foreground-muted">{gt`Reasoning limit`}</Text>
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
