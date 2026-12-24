import { botPetDrawFailureMessage } from "@t3tools/client-runtime/botPetJobs";
import { botPetStarterMotions } from "@t3tools/client-runtime/bots";
import { useAtomValue } from "@effect/atom-react";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_MAX_LEARNED_STATES,
  BOT_PET_SPECIES,
  BotPetId,
  botPetMotionLabel,
  isBotPetJobActive,
  type BotPetJob,
  type BotPetSpecies,
} from "@t3tools/contracts/botPets";
import { PROVIDER_SEND_TURN_MAX_ATTACHMENTS } from "@t3tools/contracts/chatAttachment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Effect from "effect/Effect";
import * as Exit from "effect/Exit";
import { Image } from "expo-image";
import { useGT, useMessages, type Msg } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Platform, Pressable, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import { ListChoiceRow } from "../../components/ui/ListChoiceRow";
import * as Dialog from "../../components/ui/Dialog";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { Progress } from "../../components/ui/Progress";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { uploadComposerAttachment } from "../../lib/attachmentUpload";
import { MOBILE_SHAPE } from "../../lib/designTokens";
import { pickComposerImages, type DraftComposerImageAttachment } from "../../lib/composerImages";
import { botPetEnvironment } from "../../state/bots";
import { useAtomCommand } from "../../state/use-atom-command";
import { BotPetAvatar } from "./BotPetAvatar";
import { PetDrawingBar, PetJobMachine, useBotPetJobs } from "./BotPetJobs";
import { BotTextField } from "./BotFormFields";
import { useBotEnvironments, type BotEnvironment } from "./botPresence";
import { useBotScreenActive } from "./BotsStrip";
import {
  PET_DRAWING_UNAVAILABLE,
  petJobProgressMessage,
  petRequestFailureMessage,
} from "./petCopy";
import { markPetStarted, PET_SPECIES_LABELS, useBotPet, useBotPetList } from "./petSprites";

type AddPetParams = { readonly environmentId: string };
type TeachMotionParams = { readonly environmentId: string; readonly petId: string };

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];
const GROUP_RADIUS =
  Platform.OS === "android" ? MOBILE_SHAPE.group.android : MOBILE_SHAPE.group.ios;

function usePetJob(environmentId: EnvironmentId, jobId: string | null): BotPetJob | null {
  const jobs = useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} }));
  if (jobId === null) return null;
  return AsyncResult.getOrElse(jobs, () => EMPTY_JOBS).find((job) => job.id === jobId) ?? null;
}

function StudioPage(props: { readonly title: string; readonly children: ReactNode }) {
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  return (
    <View className="flex-1 bg-screen">
      <AppBar
        title={props.title}
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
        }}
      />
      <ScreenScrollView
        keyboardShouldPersistTaps="handled"
        keyboardDismissMode="on-drag"
        contentContainerClassName="gap-5 px-4 pt-3"
        contentContainerStyle={{ paddingBottom: insets.bottom + 32 }}
      >
        {props.children}
      </ScreenScrollView>
    </View>
  );
}

/** Null while it is asked, or when the machine's server is too old to say. */
function useDrawingUnavailable(environmentId: EnvironmentId) {
  const availability = AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.drawingAvailability({ environmentId, input: {} })),
    () => null,
  );
  return availability === null || availability === "available" ? null : availability;
}

function MachineRow(props: {
  readonly machine: BotEnvironment;
  readonly selected: boolean;
  readonly separated: boolean;
  readonly disabled: boolean;
  readonly onPress: () => void;
}) {
  const m = useMessages();
  const unavailable = useDrawingUnavailable(props.machine.environmentId);
  return (
    <ListChoiceRow
      label={props.machine.label}
      {...(unavailable === null ? {} : { description: m(PET_DRAWING_UNAVAILABLE[unavailable]) })}
      selected={props.selected}
      separated={props.separated}
      disabled={props.disabled || unavailable !== null}
      onPress={props.onPress}
    />
  );
}

/** Where a drawing is: its words and a bar that fills as images come in. */
function PetJobProgress(props: { readonly environmentId: EnvironmentId; readonly job: BotPetJob }) {
  const m = useMessages();
  const { job } = props;
  return (
    <View className="gap-2">
      <Text
        className={
          job.status === "failed" ? "text-sm text-danger-foreground" : "text-sm text-foreground"
        }
      >
        {botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job))}
      </Text>
      <PetJobMachine environmentId={props.environmentId} job={job} />
      {job.status === "failed" ? null : <PetDrawingBar job={job} />}
    </View>
  );
}

/**
 * A pet drawn from a photo of the user's own animal. It goes back once the drawing is queued: the
 * pet is usable at once, picked on the screen it came from, and drawn in the background.
 */
export function BotAddPetScreen(props: StaticScreenProps<AddPetParams>) {
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const environmentId = EnvironmentId.make(props.route.params.environmentId);
  const machines = useBotEnvironments();
  const [machineId, setMachineId] = useState(environmentId);
  const [photo, setPhoto] = useState<DraftComposerImageAttachment | null>(null);
  const [name, setName] = useState("");
  const [species, setSpecies] = useState<BotPetSpecies>("other");
  const [uploading, setUploading] = useState<number | null>(null);
  const [error, setError] = useState<string | Msg | null>(null);
  const create = useAtomCommand(botPetEnvironment.create, { reportFailure: false });
  const canCreate = useAtomValue(botPetEnvironment.create.permissionAtom(machineId));
  const unavailable = useDrawingUnavailable(machineId);
  const busy = uploading !== null;
  const machineLabel =
    machines.find((machine) => machine.environmentId === machineId)?.label ?? null;

  const choose = async () => {
    const result = await pickComposerImages({
      existingCount: PROVIDER_SEND_TURN_MAX_ATTACHMENTS - 1,
    });
    if (result.error !== null) setError(result.error);
    const image = result.images[0];
    if (image !== undefined) {
      setPhoto(image);
      setError(null);
    }
  };
  const submit = async () => {
    if (photo === null || name.trim() === "" || uploading !== null) return;
    setError(null);
    setUploading(0);
    const uploaded = await Effect.runPromiseExit(
      uploadComposerAttachment(machineId, photo, (progress) => setUploading(progress)),
    );
    if (Exit.isFailure(uploaded)) {
      setUploading(null);
      setError(gt`The photo could not be uploaded. Try again.`);
      return;
    }
    const result = await create({
      environmentId: machineId,
      input: { photoAttachmentId: uploaded.value, name: name.trim(), species },
    });
    setUploading(null);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    // A pet drawn on another machine stays there, out of reach of bots on this one.
    if (machineId === environmentId) markPetStarted(machineId, result.value.petId);
    navigation.goBack();
  };

  return (
    <StudioPage title={gt`Add your own pet`}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={photo === null ? gt`Choose a photo` : gt`Choose another photo`}
        disabled={busy}
        onPress={() => void choose()}
        className="aspect-square w-full max-w-[420px] items-center justify-center self-center overflow-hidden border-continuous bg-grouped-card active:opacity-80"
        style={{ borderRadius: GROUP_RADIUS }}
      >
        {photo === null ? (
          <View className="items-center gap-2">
            <SymbolView
              name="photo"
              size={32}
              tintColorClassName="accent-foreground-muted"
              type="monochrome"
            />
            <Text className="px-6 text-center text-base text-foreground-muted">
              {gt`Choose a photo of your pet`}
            </Text>
          </View>
        ) : (
          <Image
            source={{ uri: photo.previewUri }}
            contentFit="cover"
            style={{ width: "100%", height: "100%" }}
          />
        )}
      </Pressable>
      <ListSection>
        <BotTextField
          label={gt`Name`}
          value={name}
          onChange={setName}
          maxLength={40}
          disabled={busy}
        />
        <Menu
          actions={BOT_PET_SPECIES.map((candidate) => ({
            id: candidate,
            title: m(PET_SPECIES_LABELS[candidate]),
            ...(candidate === species ? { state: "on" as const } : {}),
          }))}
          onPressAction={({ nativeEvent }) => {
            const next = BOT_PET_SPECIES.find((candidate) => candidate === nativeEvent.event);
            if (next !== undefined) setSpecies(next);
          }}
        >
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={gt`Kind of animal, ${{ value: m(PET_SPECIES_LABELS[species]) }}`}
            disabled={busy}
            className="min-h-14 flex-row items-center gap-3 border-t border-border-subtle px-4 py-3 active:opacity-70"
          >
            <Text className="text-base text-foreground">{gt`Kind of animal`}</Text>
            <Text className="min-w-0 flex-1 text-right text-sm text-foreground-muted">
              {m(PET_SPECIES_LABELS[species])}
            </Text>
          </Pressable>
        </Menu>
      </ListSection>
      <ListSection
        title={gt`Drawn on`}
        footer={
          machineId !== environmentId && machineLabel !== null
            ? gt`Only bots on ${{ machine: machineLabel }} can use this pet.`
            : undefined
        }
      >
        {machines.map((machine, index) => (
          <MachineRow
            key={machine.environmentId}
            machine={machine}
            selected={machine.environmentId === machineId}
            separated={index > 0}
            disabled={busy}
            onPress={() => setMachineId(machine.environmentId)}
          />
        ))}
      </ListSection>
      {error === null ? null : (
        <Text className="px-1 text-sm text-danger-foreground">{m(error)}</Text>
      )}
      {uploading === null ? null : (
        <View className="gap-2">
          <Text className="text-sm text-foreground">{gt`Uploading the photo.`}</Text>
          <Progress value={uploading} />
        </View>
      )}
      <Button
        label={gt`Draw my pet`}
        tone="primary"
        fullWidth
        disabled={
          !canCreate || unavailable !== null || photo === null || name.trim() === "" || busy
        }
        loading={busy}
        onPress={() => void submit()}
      />
    </StudioPage>
  );
}

/** Teaches a pet a new motion it can play, and lets learned ones go. */
export function BotTeachMotionScreen(props: StaticScreenProps<TeachMotionParams>) {
  const gt = useGT();
  const m = useMessages();
  const environmentId = EnvironmentId.make(props.route.params.environmentId);
  const petId = BotPetId.make(props.route.params.petId);
  const pet = useBotPet(environmentId, petId);
  const starters = botPetStarterMotions(useBotPetList(environmentId), petId);
  const active = useBotScreenActive();
  const [motion, setMotion] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | Msg | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [playing, setPlaying] = useState<{ readonly state: string; readonly key: number } | null>(
    null,
  );
  const pending = useBotPetJobs(environmentId, petId).find(
    (candidate) =>
      candidate.kind === "learn-motion" &&
      candidate.petId === petId &&
      isBotPetJobActive(candidate),
  );
  // A motion the bot asked for in chat shows here too, not only one taught from this screen.
  const job = usePetJob(environmentId, jobId) ?? pending ?? null;
  const petDrawing =
    useBotPetJobs(environmentId, petId).find(
      (candidate) =>
        candidate.kind === "create-pet" &&
        candidate.petId === petId &&
        isBotPetJobActive(candidate),
    ) ?? null;
  const drawMissing = useAtomCommand(botPetEnvironment.drawMissing, { reportFailure: false });
  const missing = pet.missing?.length ?? 0;
  const learn = useAtomCommand(botPetEnvironment.learnMotion, { reportFailure: false });
  const forget = useAtomCommand(botPetEnvironment.forgetMotion, { reportFailure: false });
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const atLimit = pet.learned.length >= BOT_PET_MAX_LEARNED_STATES;
  const drawing = job !== null && job.status !== "ready" && job.status !== "failed";

  const submit = async () => {
    if (motion.trim() === "" || atLimit || busy) return;
    setBusy(true);
    setError(null);
    const result = await learn({ environmentId, input: { petId, motion: motion.trim() } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    setMotion("");
    setJobId(result.value.id);
  };
  const drawRest = async () => {
    setBusy(true);
    setError(null);
    const result = await drawMissing({ environmentId, input: { petId } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
    }
  };
  const remove = (stateId: string) =>
    Dialog.confirm({
      title: gt`Forget this motion?`,
      message: botPetMotionLabel(stateId),
      confirmText: gt`Forget`,
      destructive: true,
      onConfirm: () =>
        void forget({ environmentId, input: { petId, stateId } }).then((result) => {
          if (result._tag === "Failure") {
            setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
          }
        }),
    });

  return (
    <StudioPage title={gt`Teach a motion`}>
      <View
        className="items-center gap-3 border-continuous bg-grouped-card py-6"
        style={{ borderRadius: GROUP_RADIUS }}
      >
        <BotPetAvatar
          pet={pet}
          state={playing?.state ?? "idle"}
          size={128}
          motion={active ? "auto" : "still"}
          once={playing !== null}
          replayKey={playing?.key ?? 0}
        />
        <Text className="text-sm text-foreground-muted">{m(pet.label)}</Text>
      </View>
      {petDrawing !== null ? (
        <PetJobProgress environmentId={environmentId} job={petDrawing} />
      ) : missing > 0 ? (
        <View className="gap-2">
          <Text className="px-1 text-sm text-foreground-muted">
            {gt`${{ count: missing }} motions not drawn yet`}
          </Text>
          <Button
            label={gt`Draw them`}
            size="compact"
            disabled={!canTeach || busy}
            onPress={() => void drawRest()}
          />
        </View>
      ) : null}
      {pet.learned.length > 0 ? (
        <View className="gap-2">
          <Text textRole="footnote" className="px-2 font-t3-medium text-foreground-muted">
            {gt`Learned`}
          </Text>
          <View className="flex-row flex-wrap gap-2">
            {pet.learned.map((stateId) => (
              <Menu
                key={stateId}
                shouldOpenOnLongPress
                actions={[{ id: "forget", title: gt`Forget`, attributes: { destructive: true } }]}
                onPressAction={() => remove(stateId)}
              >
                <Chip
                  label={botPetMotionLabel(stateId)}
                  selected={playing?.state === stateId}
                  onPress={() =>
                    setPlaying((current) => ({ state: stateId, key: (current?.key ?? 0) + 1 }))
                  }
                />
              </Menu>
            ))}
          </View>
        </View>
      ) : null}
      <ListSection
        footer={
          atLimit
            ? gt`A pet can learn at most ${{ count: BOT_PET_MAX_LEARNED_STATES }} motions. Long press one to forget it.`
            : undefined
        }
      >
        <BotTextField
          label={gt`New motion`}
          value={motion}
          onChange={setMotion}
          maxLength={80}
          placeholder={gt`Does a little dance`}
          disabled={drawing || atLimit}
        />
      </ListSection>
      {atLimit || starters.length === 0 ? null : (
        <View className="flex-row flex-wrap gap-2">
          {starters.map((starter) => (
            <Chip
              key={starter}
              label={starter}
              selected={motion === starter}
              disabled={drawing}
              onPress={() => setMotion(starter)}
            />
          ))}
        </View>
      )}
      {error === null ? null : (
        <Text className="px-1 text-sm text-danger-foreground">{m(error)}</Text>
      )}
      {job === null ? null : <PetJobProgress environmentId={environmentId} job={job} />}
      <Button
        label={gt`Teach it`}
        tone="primary"
        fullWidth
        disabled={!canTeach || motion.trim() === "" || atLimit || drawing}
        loading={busy}
        onPress={() => void submit()}
      />
    </StudioPage>
  );
}
