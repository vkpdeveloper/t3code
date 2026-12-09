import { useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  type BotPetId,
  type EnvironmentId,
  type ModelSelection,
} from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import {
  Pressable,
  ScrollView,
  useWindowDimensions,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useHardwareBack } from "../../lib/backHandler";
import { cn } from "../../lib/cn";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBotKey } from "../../state/bots";
import { useEnvironmentServerConfig } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { scheduledTaskDefaultModel } from "../settings/scheduledTaskDraft";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotModelRow, BotTextField, useBotPetIds } from "./BotFormFields";
import { justCreatedBotKeyAtom, useBotEnvironments, type BotEnvironment } from "./botPresence";
import { useOpenBotThread } from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { useBotPet } from "./petSprites";

type Step = "pet" | "about" | "details";

/** Making a bot: its pet first, then who it is, then where it runs. */
export function BotCreateScreen() {
  const gt = useGT();
  const navigation = useNavigation();
  const environments = useBotEnvironments();
  const [step, setStep] = useState<Step>("pet");
  const [environmentId, setEnvironmentId] = useState<EnvironmentId | null>(null);
  const environment =
    environments.find((candidate) => candidate.environmentId === environmentId) ?? environments[0];
  const previous: Step | null = step === "details" ? "about" : step === "about" ? "pet" : null;
  useHardwareBack(previous !== null, () => {
    if (previous === null) return false;
    setStep(previous);
    return true;
  });
  return (
    <View className="flex-1 bg-screen">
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
          key={environment.environmentId}
          step={step}
          onStep={setStep}
          environments={environments}
          environment={environment}
          onEnvironmentChange={setEnvironmentId}
        />
      )}
    </View>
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
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const openThread = useOpenBotThread();
  const { environmentId } = props.environment;
  const config = useEnvironmentServerConfig(environmentId);
  const petIds = useBotPetIds(environmentId);
  const [pet, setPet] = useState<BotPetId | null>(null);
  const [name, setName] = useState("");
  const [instructions, setInstructions] = useState("");
  const [antiJobs, setAntiJobs] = useState("");
  const [model, setModel] = useState<ModelSelection | null>(null);
  const [saving, setSaving] = useState(false);
  const createBot = useAtomCommand(serverEnvironment.createBot, "bot create");
  const startMaker = useAtomCommand(serverEnvironment.startBotMaker, "bot maker");
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  const chosenPet = pet ?? petIds[0] ?? null;
  const chosenModel = model ?? scheduledTaskDefaultModel(config, null);

  const m = useMessages();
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
    if (chosenPet === null || chosenModel === null || name.trim() === "" || saving) return;
    setSaving(true);
    const result = await createBot({
      environmentId,
      input: {
        name: name.trim(),
        pet: chosenPet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        modelSelection: chosenModel,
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
    if (chosenModel === null) {
      Dialog.alert(gt`No model is ready`, gt`Set up a provider on this machine first.`);
      return;
    }
    setSaving(true);
    const result = await startMaker({ environmentId, input: { modelSelection: chosenModel } });
    setSaving(false);
    if (result._tag === "Success") finish(result.value.threadId, null);
    else alertFailure(gt`Could not start the bot maker`, result);
  };

  if (props.step === "pet") {
    return (
      <View className="flex-1" style={{ paddingBottom: insets.bottom + 16 }}>
        <PetPager
          environmentId={environmentId}
          petIds={petIds}
          value={chosenPet}
          onChange={setPet}
        />
        <View className="gap-2 px-5">
          <Button
            label={gt`Next`}
            tone="primary"
            fullWidth
            disabled={chosenPet === null}
            onPress={() => props.onStep("about")}
          />
          <Button
            label={gt`Add your own pet`}
            icon="photo"
            tone="text"
            fullWidth
            onPress={() =>
              navigation.navigate("BotAddPet", { environmentId: String(environmentId) })
            }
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
        </View>
      </View>
    );
  }
  return (
    <ScreenScrollView
      keyboardShouldPersistTaps="handled"
      keyboardDismissMode="on-drag"
      contentContainerClassName="gap-5 px-4 pt-3"
      contentContainerStyle={{ paddingBottom: insets.bottom + 32 }}
    >
      {chosenPet === null ? null : (
        <View className="items-center">
          <SmallPet environmentId={environmentId} petId={chosenPet} />
        </View>
      )}
      {props.step === "about" ? (
        <>
          <ListSection>
            <BotTextField
              label={gt`Name`}
              value={name}
              onChange={setName}
              maxLength={BOT_NAME_MAX_LENGTH}
              placeholder={gt`Scout`}
            />
            <BotTextField
              label={gt`What it does`}
              value={instructions}
              onChange={setInstructions}
              maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
              placeholder={gt`Its one job, and how it talks`}
              multiline
              borderTop
            />
          </ListSection>
          <Button
            label={gt`Next`}
            tone="primary"
            fullWidth
            disabled={name.trim() === ""}
            onPress={() => props.onStep("details")}
          />
        </>
      ) : (
        <>
          <ListSection>
            {props.environments.length > 1 ? (
              <Menu
                actions={props.environments.map((candidate) => ({
                  id: candidate.environmentId,
                  title: candidate.label,
                  ...(candidate.environmentId === environmentId ? { state: "on" as const } : {}),
                }))}
                onPressAction={({ nativeEvent }) => {
                  const next = props.environments.find(
                    (candidate) => candidate.environmentId === nativeEvent.event,
                  );
                  if (next !== undefined) props.onEnvironmentChange(next.environmentId);
                }}
              >
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={gt`Machine, ${{ value: props.environment.label }}`}
                  className="min-h-14 flex-row items-center gap-3 px-4 py-3 active:opacity-70"
                >
                  <Text className="text-base text-foreground">{gt`Machine`}</Text>
                  <Text
                    className="min-w-0 flex-1 text-right text-sm text-foreground-muted"
                    numberOfLines={1}
                  >
                    {props.environment.label}
                  </Text>
                </Pressable>
              </Menu>
            ) : null}
            <BotModelRow
              label={gt`Model`}
              environmentId={environmentId}
              projectId={null}
              value={chosenModel}
              onChange={(next) => setModel(next)}
              borderTop={props.environments.length > 1}
            />
          </ListSection>
          <ListSection>
            <BotTextField
              label={gt`Things it must not do`}
              value={antiJobs}
              onChange={setAntiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              placeholder={gt`Optional`}
              multiline
            />
          </ListSection>
          <Button
            label={gt`Create bot`}
            tone="primary"
            fullWidth
            disabled={!canCreate || chosenModel === null || name.trim() === "" || saving}
            loading={saving}
            onPress={() => void create()}
          />
        </>
      )}
    </ScreenScrollView>
  );
}

function SmallPet(props: { readonly environmentId: EnvironmentId; readonly petId: BotPetId }) {
  const pet = useBotPet(props.environmentId, props.petId);
  return <BotPetAvatar pet={pet} state="idle" size={72} motion="still" />;
}

/** One pet per page; the pet that settles in view waves hello. */
function PetPager(props: {
  readonly environmentId: EnvironmentId;
  readonly petIds: ReadonlyArray<BotPetId>;
  readonly value: BotPetId | null;
  readonly onChange: (pet: BotPetId) => void;
}) {
  const { width } = useWindowDimensions();
  const active = useBotScreenActive();
  const index = Math.max(
    0,
    props.petIds.findIndex((petId) => petId === props.value),
  );
  const settle = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const next = props.petIds[Math.round(event.nativeEvent.contentOffset.x / width)];
    if (next !== undefined && next !== props.value) props.onChange(next);
  };
  return (
    <View className="flex-1 justify-center">
      <ScrollView
        horizontal
        pagingEnabled
        showsHorizontalScrollIndicator={false}
        contentOffset={{ x: index * width, y: 0 }}
        onMomentumScrollEnd={settle}
        className="grow-0"
      >
        {props.petIds.map((petId) => (
          <PetPage
            key={petId}
            environmentId={props.environmentId}
            petId={petId}
            width={width}
            current={petId === (props.value ?? props.petIds[0])}
            active={active}
          />
        ))}
      </ScrollView>
      <View className="flex-row justify-center gap-1.5 pt-4">
        {props.petIds.map((petId, dot) => (
          <View
            key={petId}
            className={cn(
              "h-1.5 rounded-full",
              dot === index ? "w-4 bg-primary" : "w-1.5 bg-border",
            )}
          />
        ))}
      </View>
    </View>
  );
}

function PetPage(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly width: number;
  readonly current: boolean;
  readonly active: boolean;
}) {
  const m = useMessages();
  const pet = useBotPet(props.environmentId, props.petId);
  return (
    <View className="items-center gap-4" style={{ width: props.width }}>
      <BotPetAvatar
        pet={pet}
        state={props.current ? "greeting" : "idle"}
        size={176}
        motion={props.current && props.active ? "auto" : "still"}
      />
      <Text className="font-t3-bold text-2xl text-foreground">{m(pet.label)}</Text>
    </View>
  );
}
