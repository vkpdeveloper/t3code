import { useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  type BotVoice,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import { msg, useGT, useMessages } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { View } from "react-native";
import { KeyboardAvoidingView, useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListActionRow } from "../../components/ui/ListActionRow";
import { ListSection } from "../../components/ui/ListSection";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useHardwareBack } from "../../lib/backHandler";
import { cn } from "../../lib/cn";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBotKey } from "../../state/bots";
import { useEnvironmentServerConfig } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { scheduledTaskDefaultModel } from "@t3tools/client-runtime/scheduled-task-model";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotVoiceField } from "./BotVoiceField";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  useBotModelDraft,
  useBotPetIds,
} from "./BotFormFields";
import { justCreatedBotKeyAtom, useBotEnvironments, type BotEnvironment } from "./botPresence";
import { useOpenBotThread } from "./botRoutes";
import { useBotPet, usePickStartedPet } from "./petSprites";

const STEPS = ["pet", "about", "where"] as const;
type Step = (typeof STEPS)[number];

const MODEL_DRAFT_KEY = "create";

// Tapping one fills an empty "What it does" field; the user edits it from there.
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

/** Making a bot: its pet first, then who it is, then where it runs. */
export function BotCreateScreen() {
  const gt = useGT();
  const navigation = useNavigation();
  const environments = useBotEnvironments();
  const [step, setStep] = useState<Step>("pet");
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
        <EmptyState
          variant="plain"
          title={gt`No machine is ready for bots`}
          detail={gt`Connect a machine and turn on Bots in its Labs settings.`}
        />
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
  const { environmentId } = props.environment;
  const config = useEnvironmentServerConfig(environmentId);
  const petIds = useBotPetIds(environmentId);
  const [pet, setPet] = useState<BotPetId | null>(null);
  usePickStartedPet(environmentId, setPet);
  const [name, setName] = useState("");
  const [instructions, setInstructions] = useState("");
  const [antiJobs, setAntiJobs] = useState("");
  const [antiJobsOpen, setAntiJobsOpen] = useState(false);
  const [voice, setVoice] = useState<BotVoice | null>(null);
  const [saving, setSaving] = useState(false);
  const { value: model, reset: resetModel } = useBotModelDraft(
    MODEL_DRAFT_KEY,
    scheduledTaskDefaultModel(config, null),
  );
  const createBot = useAtomCommand(serverEnvironment.createBot, "bot create");
  const startMaker = useAtomCommand(serverEnvironment.startBotMaker, "bot maker");
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  // A pet made from a photo lives on one machine; another machine falls back to the first pet.
  const chosenPet = pet !== null && petIds.includes(pet) ? pet : (petIds[0] ?? null);
  const trimmedName = name.trim();

  // The screen stays as it was, so the user can fix what the server refused and try again.
  const alertFailure = (title: string, failure: Parameters<typeof squashAtomCommandFailure>[0]) =>
    Dialog.alert(title, errorDisplayMessage(squashAtomCommandFailure(failure), m) ?? undefined);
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
      alertFailure(gt`Could not create the bot`, result);
      return;
    }
    finish(result.value.bot.threadId, environmentBotKey(environmentId, result.value.bot.id));
  };
  const createWithChat = async () => {
    if (model === null) {
      Dialog.alert(gt`No model is ready`, gt`Set up a provider on this machine first.`);
      return;
    }
    setSaving(true);
    const result = await startMaker({ environmentId, input: { modelSelection: model } });
    setSaving(false);
    if (result._tag === "Success") finish(result.value.threadId, null);
    else alertFailure(gt`Could not start the bot maker`, result);
  };

  if (props.step === "pet") {
    return (
      <StepPage
        step="pet"
        title={gt`Pick a pet`}
        footer={
          <>
            <Button
              label={gt`Next`}
              tone="primary"
              fullWidth
              disabled={chosenPet === null}
              onPress={() => props.onStep("about")}
            />
            <Button
              label={gt`Create with chat`}
              icon="text.bubble"
              tone="text"
              fullWidth
              disabled={!canCreate || saving}
              loading={saving}
              onPress={() => void createWithChat()}
            />
          </>
        }
      >
        <View className="-mx-1.5">
          <BotPetGrid
            large
            environmentId={environmentId}
            value={chosenPet ?? ""}
            onChange={setPet}
            onAdd={() => navigation.navigate("BotAddPet", { environmentId: String(environmentId) })}
          />
        </View>
      </StepPage>
    );
  }

  if (props.step === "about") {
    return (
      <StepPage
        step="about"
        title={gt`Who is it?`}
        footer={
          <Button
            label={gt`Next`}
            tone="primary"
            fullWidth
            disabled={trimmedName === ""}
            onPress={() => props.onStep("where")}
          />
        }
      >
        <ListSection>
          <View className="flex-row items-center gap-3 px-4 py-3">
            {chosenPet === null ? null : (
              <SmallPet environmentId={environmentId} petId={chosenPet} size={56} />
            )}
            <View className="min-w-0 flex-1 gap-1">
              <Text className="text-sm text-foreground-muted">{gt`Name`}</Text>
              <TextInput
                accessibilityLabel={gt`Name`}
                value={name}
                onChangeText={setName}
                maxLength={BOT_NAME_MAX_LENGTH}
                placeholder={gt`Scout`}
                autoCapitalize="words"
                returnKeyType="done"
                className="min-h-9 font-sans text-lg text-foreground"
              />
            </View>
          </View>
        </ListSection>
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
            <BotVoiceField value={voice} onChange={setVoice} borderTop />
          </ListSection>
          {instructions === "" ? (
            <View className="flex-row flex-wrap gap-2">
              {INSTRUCTION_EXAMPLES.map((example) => (
                <Chip
                  key={m(example.label)}
                  label={m(example.label)}
                  icon="plus"
                  onPress={() => setInstructions(m(example.text))}
                />
              ))}
            </View>
          ) : null}
        </View>
        <ListSection>
          {antiJobsOpen || antiJobs !== "" ? (
            <BotTextField
              label={gt`Things it must not do`}
              value={antiJobs}
              onChange={setAntiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              placeholder={gt`Never push to main`}
              multiline
              autoFocus={antiJobs === ""}
            />
          ) : (
            <ListActionRow
              icon="plus"
              label={gt`Things it must not do`}
              detail={gt`Optional`}
              onPress={() => setAntiJobsOpen(true)}
            />
          )}
        </ListSection>
      </StepPage>
    );
  }

  return (
    <StepPage
      step="where"
      title={gt`Where ${{ name: trimmedName }} runs`}
      leading={
        chosenPet === null ? undefined : (
          <SmallPet environmentId={environmentId} petId={chosenPet} size={48} />
        )
      }
      footer={
        <Button
          label={gt`Create bot`}
          tone="primary"
          fullWidth
          disabled={!canCreate || model === null || trimmedName === "" || saving}
          loading={saving}
          onPress={() => void create()}
        />
      }
    >
      <ListSection
        footer={model === null ? gt`Set up a provider on this machine first.` : undefined}
      >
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
          draftKey={MODEL_DRAFT_KEY}
          value={model}
          borderTop
        />
      </ListSection>
    </StepPage>
  );
}

/** One step: its progress, a title, the content, and its actions pinned above the keyboard. */
function StepPage(props: {
  readonly step: Step;
  readonly title: string;
  readonly leading?: ReactNode;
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
        <View className="flex-row items-center gap-3">
          {props.leading}
          <Text
            accessibilityRole="header"
            className="min-w-0 flex-1 font-t3-bold text-2xl text-foreground"
            numberOfLines={2}
          >
            {props.title}
          </Text>
        </View>
        {props.children}
      </ScreenScrollView>
      <View
        className="w-full max-w-[720px] gap-1 self-center px-4 pt-3"
        style={{ paddingBottom: keyboardVisible ? 12 : Math.max(insets.bottom, 12) + 4 }}
      >
        {props.footer}
      </View>
    </View>
  );
}

function SmallPet(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly size: number;
}) {
  const pet = useBotPet(props.environmentId, props.petId);
  return <BotPetAvatar pet={pet} state="idle" size={props.size} motion="still" />;
}
