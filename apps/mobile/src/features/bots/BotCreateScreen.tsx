import { useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import { nextBotReadyName } from "@t3tools/client-runtime/bots";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import { AuthSettingsWriteScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  type BotVoice,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import { msg, useGT, useMessages } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import { KeyboardAvoidingView, useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { EnvironmentMachineSymbol } from "../../components/EnvironmentMachineSymbol";
import { AppBar } from "../../components/ui/AppBar";
import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import * as Dialog from "../../components/ui/Dialog";
import { ListRow } from "../../components/ui/ListRow";
import { ListSection } from "../../components/ui/ListSection";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useHardwareBack } from "../../lib/backHandler";
import { cn } from "../../lib/cn";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBotKey, useEnvironmentBots } from "../../state/bots";
import { useEnvironmentServerConfig } from "../../state/entities";
import { environmentPresentations } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { useEnvironmentScope } from "../../state/session";
import { useAtomCommand } from "../../state/use-atom-command";
import { scheduledTaskDefaultModel } from "@t3tools/client-runtime/scheduled-task-model";
import { pushSettingsPage } from "../settings/settings-navigation";
import { alertBotFailure } from "./botFailureAlert";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotVoiceField } from "./BotVoiceField";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  useBotModelDraft,
  useBotModelLabel,
  useBotPetIds,
} from "./BotFormFields";
import { justCreatedBotKeyAtom, useBotEnvironments, type BotEnvironment } from "./botPresence";
import { useOpenBotThread } from "./botRoutes";
import { useBotPet, usePickStartedPet } from "./petSprites";

const STEPS = ["job", "who"] as const;
type Step = (typeof STEPS)[number];

const MODEL_DRAFT_KEY = "create";

// Tapping one fills "What it does", after anything the user wrote there; they edit it from there.
const INSTRUCTION_EXAMPLES = [
  {
    label: msg("Watch my pull requests"),
    text: msg(
      "Keep an eye on my open pull requests. Tell me when one needs a review or a fix, in a line or two.",
    ),
  },
  {
    label: msg("Morning summary"),
    text: msg("Each morning, sum up what changed in my projects yesterday in a few bullet points."),
  },
  {
    label: msg("Fix failing tests"),
    text: msg("When tests fail, find out why and suggest a fix. Ask before changing any code."),
  },
];

/** Making a bot: what it does first, then who it is. */
export function BotCreateScreen() {
  const gt = useGT();
  const navigation = useNavigation();
  const environments = useBotEnvironments();
  const [step, setStep] = useState<Step>("job");
  const [environmentId, setEnvironmentId] = useState<EnvironmentId | null>(null);
  const environment =
    environments.find((candidate) => candidate.environmentId === environmentId) ?? environments[0];
  const previous = STEPS[STEPS.indexOf(step) - 1] ?? null;
  useHardwareBack(previous !== null, () => {
    if (previous === null) return false;
    setStep(previous);
    return true;
  });
  return (
    <KeyboardAvoidingView automaticOffset behavior="height" className="flex-1 bg-screen">
      <AppBar
        title={gt`New bot`}
        onBack={() => {
          if (previous !== null) setStep(previous);
          else if (navigation.canGoBack()) navigation.goBack();
        }}
      />
      {environment === undefined ? (
        <NoBotMachine />
      ) : (
        <BotCreateFlow
          step={step}
          onStep={setStep}
          environments={environments}
          environment={environment}
          onEnvironmentChange={setEnvironmentId}
        />
      )}
    </KeyboardAvoidingView>
  );
}

/** Why no machine can take a bot, with the button that changes it. */
function NoBotMachine() {
  const gt = useGT();
  const navigation = useNavigation();
  const presentations = useAtomValue(environmentPresentations.presentationsAtom);
  const machines = [...presentations].map(([environmentId, presentation]) => ({
    environmentId,
    label: presentation.serverConfig?.environment.label ?? presentation.entry.target.label,
    phase: presentation.connection.phase,
  }));
  const connected = machines.filter((machine) => machine.phase === "connected");
  const away = machines.filter(
    (machine) => machine.phase === "offline" || machine.phase === "error",
  );
  return (
    <View className="flex-1 items-center justify-center gap-3 px-8">
      <SymbolView
        name="desktopcomputer"
        size={32}
        tintColorClassName="accent-icon-muted"
        type="monochrome"
      />
      <Text textRole="headline" className="text-center font-t3-semibold text-foreground">
        {gt`No machine is ready for bots`}
      </Text>
      {away.map((machine) => (
        <Text key={machine.environmentId} className="text-center text-sm text-foreground-muted">
          {gt`${{ machine: machine.label }} is offline`}
        </Text>
      ))}
      {connected.map((machine) => (
        <TurnOnBots
          key={machine.environmentId}
          environmentId={machine.environmentId}
          machine={connected.length > 1 ? machine.label : null}
        />
      ))}
      {connected.length > 0 ? null : (
        <Button
          label={gt`Connect a machine`}
          tone="primary"
          onPress={() => pushSettingsPage(navigation, "SettingsEnvironmentNew")}
        />
      )}
    </View>
  );
}

function TurnOnBots(props: {
  readonly environmentId: EnvironmentId;
  /** Named when more than one machine offers this. */
  readonly machine: string | null;
}) {
  const { environmentId, machine } = props;
  const gt = useGT();
  const m = useMessages();
  const [saving, setSaving] = useState(false);
  const writable = useEnvironmentScope(environmentId, AuthSettingsWriteScope);
  const updateSettings = useAtomCommand(serverEnvironment.updateSettings, "bots turn on");
  const turnOn = async () => {
    setSaving(true);
    const result = await updateSettings({
      environmentId,
      input: { patch: { botsEnabled: true } },
    });
    setSaving(false);
    alertBotFailure(gt`Could not save settings`, result, m);
  };
  return (
    <Button
      label={machine === null ? gt`Turn on Bots` : gt`Turn on Bots on ${{ machine }}`}
      tone="primary"
      disabled={!writable}
      loading={saving}
      onPress={() => void turnOn()}
    />
  );
}

function BotCreateFlow(props: {
  readonly step: Step;
  readonly onStep: (step: Step) => void;
  readonly environments: ReadonlyArray<BotEnvironment>;
  readonly environment: BotEnvironment;
  readonly onEnvironmentChange: (environmentId: EnvironmentId) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const openThread = useOpenBotThread();
  const { environmentId, label: machine } = props.environment;
  const config = useEnvironmentServerConfig(environmentId);
  const petIds = useBotPetIds(environmentId);
  const bots = useEnvironmentBots();
  const [pet, setPet] = useState<BotPetId | null>(null);
  usePickStartedPet(environmentId, setPet);
  /** Null until the user types one: the name is a ready one that fits the pet. */
  const [typedName, setTypedName] = useState<string | null>(null);
  /** A ready name the user went on to; it holds for the pet it was for. */
  const [shuffled, setShuffled] = useState<{
    readonly pet: BotPetId;
    readonly name: string;
  } | null>(null);
  const [instructions, setInstructions] = useState("");
  const [antiJobs, setAntiJobs] = useState("");
  const [moreOpen, setMoreOpen] = useState(false);
  const [placeOpen, setPlaceOpen] = useState(false);
  const [voice, setVoice] = useState<BotVoice | null>(null);
  const [saving, setSaving] = useState(false);
  const {
    value: model,
    set: setModel,
    reset: resetModel,
  } = useBotModelDraft(MODEL_DRAFT_KEY, scheduledTaskDefaultModel(config, null));
  const modelLabel = useBotModelLabel(environmentId, null, model).label;
  const createBot = useAtomCommand(serverEnvironment.createBot, "bot create");
  const startMaker = useAtomCommand(serverEnvironment.startBotMaker, "bot maker");
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  // A pet made from a photo lives on one machine; another machine falls back to the first pet.
  const chosenPet = pet !== null && petIds.includes(pet) ? pet : (petIds[0] ?? null);
  const taken = bots
    .filter((entry) => entry.environmentId === environmentId)
    .map((entry) => entry.bot.name);
  const readyName =
    chosenPet === null
      ? ""
      : shuffled?.pet === chosenPet
        ? shuffled.name
        : nextBotReadyName(chosenPet, taken);
  const name = typedName ?? readyName;
  const trimmedName = name.trim();

  // The screen stays as it was, so the user can fix what the server refused and try again.
  const offerRetry = (
    title: string,
    failure: Parameters<typeof squashAtomCommandFailure>[0],
    retry: () => Promise<void>,
  ) =>
    Dialog.alert(title, undefined, [
      { text: gt`Cancel`, style: "cancel" },
      {
        text: gt`Details`,
        onPress: () =>
          Dialog.alert(
            title,
            errorDisplayMessage(squashAtomCommandFailure(failure), m) ?? undefined,
          ),
      },
      { text: gt`Try again`, onPress: () => void retry() },
    ]);
  const finish = (threadId: string, botKey: string | null) => {
    if (botKey !== null) {
      appAtomRegistry.set(justCreatedBotKeyAtom, botKey);
      // Long enough for the chat to open and the pet to wave once.
      setTimeout(() => {
        if (appAtomRegistry.get(justCreatedBotKeyAtom) === botKey) {
          appAtomRegistry.set(justCreatedBotKeyAtom, null);
        }
      }, 4_000);
    }
    navigation.goBack();
    openThread({ environmentId, threadId });
  };
  const create = async () => {
    if (chosenPet === null || model === null || trimmedName === "" || saving) return;
    setSaving(true);
    const result = await createBot({
      environmentId,
      input: {
        name: trimmedName,
        pet: chosenPet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        modelSelection: model,
        ...(voice === null ? {} : { voice }),
      },
    });
    setSaving(false);
    if (result._tag !== "Success") {
      offerRetry(gt`Could not create ${{ name: trimmedName }}.`, result, create);
      return;
    }
    finish(result.value.bot.threadId, environmentBotKey(environmentId, result.value.bot.id));
  };
  const createByChatting = async () => {
    if (model === null || saving) return;
    setSaving(true);
    const result = await startMaker({ environmentId, input: { modelSelection: model } });
    setSaving(false);
    if (result._tag === "Success") finish(result.value.threadId, null);
    else offerRetry(gt`Could not start the chat.`, result, createByChatting);
  };
  const addExample = (text: string) => {
    const written = instructions.trim();
    if (written.includes(text)) return;
    const replaces =
      written === "" || INSTRUCTION_EXAMPLES.some((example) => m(example.text) === written);
    const next = replaces ? text : `${written}\n${text}`;
    if (next.length <= BOT_INSTRUCTIONS_MAX_LENGTH) setInstructions(next);
  };
  const signIn =
    model !== null ? null : (
      <View className="gap-2">
        <Text className="text-sm text-foreground-muted">
          {gt`Sign in to Claude, Codex or another agent on ${{ machine }} first.`}
        </Text>
        <Button
          label={gt`Sign in`}
          fullWidth
          onPress={() => pushSettingsPage(navigation, "SettingsProviderAccounts")}
        />
      </View>
    );

  if (props.step === "job") {
    return (
      <StepPage
        key="job"
        step="job"
        title={gt`What should it do?`}
        footer={
          <>
            <Button label={gt`Next`} tone="primary" fullWidth onPress={() => props.onStep("who")} />
            <Button
              label={gt`Make it by chatting`}
              icon="text.bubble"
              fullWidth
              disabled={!canCreate || model === null}
              loading={saving}
              onPress={() => void createByChatting()}
            />
          </>
        }
      >
        {signIn}
        <View className="gap-3">
          <ListSection>
            <BotTextField
              label={gt`What it does`}
              value={instructions}
              onChange={setInstructions}
              maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
              placeholder={gt`Its one job`}
              multiline
            />
          </ListSection>
          <View className="flex-row flex-wrap gap-2">
            {INSTRUCTION_EXAMPLES.map((example) => (
              <Chip
                key={example.label}
                label={m(example.label)}
                icon="plus"
                onPress={() => addExample(m(example.text))}
              />
            ))}
          </View>
        </View>
      </StepPage>
    );
  }

  return (
    <StepPage
      key="who"
      step="who"
      title={gt`Who is it?`}
      footer={
        <>
          <Text className="text-center text-sm text-foreground-muted">
            {gt`It can read and change files on ${{ machine }}.`}
          </Text>
          <Button
            label={gt`Create bot`}
            tone="primary"
            fullWidth
            disabled={!canCreate || model === null || trimmedName === ""}
            loading={saving}
            onPress={() => void create()}
          />
        </>
      }
    >
      <ListSection>
        <View className="flex-row items-center gap-3 py-3 ps-4 pe-2">
          {chosenPet === null ? null : <SmallPet environmentId={environmentId} petId={chosenPet} />}
          <View className="min-w-0 flex-1 gap-1">
            <Text className="text-sm text-foreground-muted">{gt`Name`}</Text>
            <TextInput
              accessibilityLabel={gt`Name`}
              value={name}
              onChangeText={setTypedName}
              maxLength={BOT_NAME_MAX_LENGTH}
              autoCapitalize="words"
              returnKeyType="done"
              className="min-h-9 font-sans text-lg text-foreground"
            />
          </View>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={gt`Another name`}
            onPress={() => {
              if (chosenPet === null) return;
              setTypedName(null);
              setShuffled({ pet: chosenPet, name: nextBotReadyName(chosenPet, taken, readyName) });
            }}
            className="size-11 items-center justify-center active:opacity-60"
          >
            <SymbolView
              name="arrow.triangle.2.circlepath"
              size={20}
              tintColorClassName="accent-icon"
              type="monochrome"
            />
          </Pressable>
        </View>
      </ListSection>
      <ListSection>
        <BotPetGrid
          environmentId={environmentId}
          value={chosenPet ?? ""}
          onChange={setPet}
          onAdd={() => navigation.navigate("BotAddPet", { environmentId: String(environmentId) })}
        />
      </ListSection>
      {signIn}
      {placeOpen || modelLabel === null ? (
        <ListSection separated>
          <BotMachineRow
            value={props.environment}
            choices={{
              environments: props.environments,
              onChange: (next) => {
                if (next === environmentId) return;
                // Models and their options belong to one machine's providers.
                resetModel();
                props.onEnvironmentChange(next);
              },
            }}
          />
          <BotModelRow
            label={gt`Model`}
            environmentId={environmentId}
            projectId={null}
            value={model}
            onPress={() => {
              setModel(model);
              navigation.navigate("BotModel", {
                environmentId: String(environmentId),
                draftKey: MODEL_DRAFT_KEY,
              });
            }}
          />
        </ListSection>
      ) : (
        <ListSection>
          <ListRow
            leading={
              <EnvironmentMachineSymbol
                kind={resolveEnvironmentMachineKind(config)}
                size={22}
                tintColorClassName="accent-icon"
              />
            }
            label={gt`Runs on ${{ machine }}`}
            description={gt`With ${{ model: modelLabel }}`}
            onPress={() => setPlaceOpen(true)}
          />
        </ListSection>
      )}
      {moreOpen ? (
        <ListSection separated>
          <BotVoiceField value={voice} onChange={setVoice} />
          <BotTextField
            label={gt`Things it must not do`}
            value={antiJobs}
            onChange={setAntiJobs}
            maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
            placeholder={gt`Never push to main`}
            multiline
          />
        </ListSection>
      ) : (
        <ListSection>
          <ListRow
            label={gt`More`}
            description={gt`How it talks, and things it must not do`}
            onPress={() => setMoreOpen(true)}
          />
        </ListSection>
      )}
    </StepPage>
  );
}

/** One step: its progress, a title, the content, and its actions pinned above the keyboard. */
function StepPage(props: {
  readonly step: Step;
  readonly title: string;
  readonly children: ReactNode;
  readonly footer: ReactNode;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  const keyboardVisible = useKeyboardState((state) => state.isVisible);
  const index = STEPS.indexOf(props.step);
  return (
    <View className="flex-1">
      <View
        accessible
        accessibilityLabel={gt`Step ${{ step: index + 1 }} of ${{ count: STEPS.length }}`}
        className="w-full max-w-[720px] flex-row gap-1.5 self-center px-4 pt-2"
      >
        {STEPS.map((step, position) => (
          <View
            key={step}
            className={cn(
              "h-1 flex-1 rounded-full",
              position <= index ? "bg-primary" : "bg-border",
            )}
          />
        ))}
      </View>
      <ScreenScrollView
        // The whole screen already avoids the keyboard, keeping the footer above it.
        avoidsKeyboard={false}
        keyboardShouldPersistTaps="handled"
        keyboardDismissMode="on-drag"
        contentContainerClassName="gap-5 px-4 pt-5 pb-6"
      >
        <Text
          accessibilityRole="header"
          className="font-t3-bold text-2xl text-foreground"
          numberOfLines={2}
        >
          {props.title}
        </Text>
        {props.children}
      </ScreenScrollView>
      <View
        className="w-full max-w-[720px] gap-2 self-center px-4 pt-3"
        style={{ paddingBottom: keyboardVisible ? 12 : Math.max(insets.bottom, 12) + 4 }}
      >
        {props.footer}
      </View>
    </View>
  );
}

function SmallPet(props: { readonly environmentId: EnvironmentId; readonly petId: BotPetId }) {
  const pet = useBotPet(props.environmentId, props.petId);
  return <BotPetAvatar pet={pet} state="idle" size={56} motion="still" />;
}
