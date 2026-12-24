import { useAtomValue } from "@effect/atom-react";
import { botPetDrawFailureMessage } from "@t3tools/client-runtime/botPetJobs";
import { botPetStarterMotions } from "@t3tools/client-runtime/bots";
import { runAtomCommand, squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_MAX_LEARNED_STATES,
  BOT_PET_SPECIES,
  BotPetId,
  type BotPetJob,
  botPetMotionLabel,
  type BotPetSpecies,
  isBotPetJobActive,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { msg, type Msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";
import { Platform } from "nitro-ui-core";
import { useNavigation, useRoute } from "nitro-ui-navigation";
import { Image, Text, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRoutes } from "../../routes.ts";
import { botPetEnvironment } from "../../state/bots.ts";
import {
  uploadAttachmentsForSend,
  useAttachmentUploadStatus,
} from "../../state/composerAttachments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Button } from "../../ui/Button.tsx";
import { ContextMenu } from "../../ui/ContextMenu.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { confirm } from "../../ui/uikit.ts";
import { ChoiceRow } from "../settings/controls.tsx";
import { discardPetPhoto, type PetPhoto, pickPetPhoto } from "./botAddPetPhoto.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import { BotTextField, BotValueRow } from "./BotFormFields.tsx";
import { BotScreen } from "./BotPage.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { PetDrawingBar, PetJobMachine, useAllPetJobs, useBotPetJobs } from "./BotPetJobs.tsx";
import { type BotEnvironment, useBotEnvironments, useBotScreenActive } from "./botPresence.ts";
import {
  PET_DRAWING_UNAVAILABLE,
  petJobProgressMessage,
  petRequestFailureMessage,
} from "./petCopy.ts";
import { markPetStarted, PET_SPECIES_LABELS, useBotPet, useBotPetList } from "./petSprites.ts";

const CARD_RADIUS = Platform.OS === "android" ? 28 : 24;
const FILL_LAYOUT = { position: "absolute", top: 0, left: 0, right: 0, bottom: 0 } as const;
const QUIET = { reportFailure: false } as const;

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
  readonly disabled: boolean;
  readonly onPress: () => void;
}) {
  const m = useMessages();
  const unavailable = useDrawingUnavailable(props.machine.environmentId);
  return (
    <ChoiceRow
      title={props.machine.label}
      {...(unavailable === null ? {} : { description: m(PET_DRAWING_UNAVAILABLE[unavailable]) })}
      selected={props.selected}
      disabled={props.disabled || unavailable !== null}
      onPress={props.onPress}
    />
  );
}

function StudioError(props: { readonly error: string | Msg }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Text
      fontSize={size("footnote")}
      color={theme.danger}
      numberOfLines={0}
      layout={{ paddingLeft: 4, paddingRight: 4 }}
    >
      {m(props.error)}
    </Text>
  );
}

/** Where a drawing is: its words and a bar that fills as images come in. */
function PetJobProgress(props: { readonly environmentId: EnvironmentId; readonly job: BotPetJob }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { job } = props;
  const failed = job.status === "failed";
  return (
    <View layout={{ gap: 8 }}>
      <Text
        fontSize={size("footnote")}
        color={failed ? theme.danger : theme.foreground}
        numberOfLines={0}
      >
        {botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job))}
      </Text>
      <PetJobMachine environmentId={props.environmentId} job={job} />
      {failed ? null : <PetDrawingBar job={job} />}
    </View>
  );
}

/** The photo on its way to the machine: its words and how much of it has arrived. */
function PhotoUploadProgress(props: { readonly progress: number }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <View layout={{ gap: 8 }}>
      <Text fontSize={size("footnote")} color={theme.foreground}>
        {m(msg("Uploading the photo."))}
      </Text>
      <View
        layout={{ height: 4, overflow: "hidden" }}
        style={{ background: theme.subtleStrong, cornerRadius: 2 }}
      >
        <View
          layout={{ height: 4, width: `${Math.round(props.progress * 100)}%` }}
          style={{ background: theme.primary, cornerRadius: 2 }}
        />
      </View>
    </View>
  );
}

/**
 * A pet drawn from a photo of the user's own animal. It goes back once the drawing is queued: the
 * pet is usable at once, picked on the screen it came from, and drawn in the background.
 */
export function BotAddPetScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const navigation = useNavigation();
  const { environmentId } = useRoute().params as BotRoutes["BotAddPet"];
  const machines = useBotEnvironments();
  const [machineId, setMachineId] = useState(environmentId);
  const [photo, setPhoto] = useState<PetPhoto | null>(null);
  const [name, setName] = useState("");
  const [species, setSpecies] = useState<BotPetSpecies>("other");
  const [stage, setStage] = useState<"idle" | "uploading" | "creating">("idle");
  const [error, setError] = useState<string | Msg | null>(null);
  const upload = useAttachmentUploadStatus(machineId, photo?.attachment.id ?? "");
  const canCreate = useAtomValue(botPetEnvironment.create.permissionAtom(machineId));
  const unavailable = useDrawingUnavailable(machineId);
  const busy = stage !== "idle";
  const machineLabel =
    machines.find((machine) => machine.environmentId === machineId)?.label ?? null;

  // The cached copy goes with the screen, but not from under an upload that is still reading it.
  const leftBehind = useRef<PetPhoto | null>(null);
  useEffect(() => {
    leftBehind.current = busy ? null : photo;
  }, [busy, photo]);
  useEffect(
    () => () => {
      if (leftBehind.current !== null) discardPetPhoto(leftBehind.current);
    },
    [],
  );

  const choose = async () => {
    const result = await pickPetPhoto(m);
    if (result._tag === "Cancelled") return;
    if (result._tag === "Failed") {
      setError(result.message);
      return;
    }
    if (photo !== null) discardPetPhoto(photo);
    setPhoto(result.photo);
    setError(null);
  };
  const submit = async () => {
    if (photo === null || name.trim() === "" || busy) return;
    setError(null);
    setStage("uploading");
    const uploaded = await uploadAttachmentsForSend(machineId, [photo.attachment]);
    const reference = uploaded._tag === "Ready" ? uploaded.references[0] : undefined;
    if (reference === undefined) {
      setStage("idle");
      setError(msg("The photo could not be uploaded. Try again."));
      return;
    }
    setStage("creating");
    const result = await runAtomCommand(
      appAtomRegistry,
      botPetEnvironment.create,
      {
        environmentId: machineId,
        input: { photoAttachmentId: reference.id, name: name.trim(), species },
      },
      QUIET,
    );
    if (result._tag === "Failure") {
      setStage("idle");
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    discardPetPhoto(photo);
    // A pet drawn on another machine stays there, out of reach of bots on this one.
    if (machineId === environmentId) markPetStarted(machineId, result.value.petId);
    // The user may have gone back during the upload, and that page is not this one's to close.
    if (navigation.isFocused()) navigation.goBack();
  };

  return (
    <BotScreen title={m(msg("Add your own pet"))} lazy>
      <View key="photo" layout={{ alignItems: "center" }}>
        <Pressable
          disabled={busy}
          onPress={() => void choose()}
          layout={{
            width: "100%",
            maxWidth: 420,
            aspectRatio: 1,
            alignItems: "center",
            justifyContent: "center",
            overflow: "hidden",
          }}
          style={{ background: theme.groupedCard, cornerRadius: CARD_RADIUS }}
        >
          {photo === null ? (
            <View layout={{ alignItems: "center", gap: 8 }}>
              <Icon name="photo" size={32} color={theme.muted} />
              <Text
                fontSize={size("body")}
                color={theme.muted}
                textAlign="center"
                numberOfLines={0}
                layout={{ paddingLeft: rem(1.5), paddingRight: rem(1.5) }}
              >
                {m(msg("Choose a photo of your pet"))}
              </Text>
            </View>
          ) : (
            <Image image={photo.image} resizeMode="cover" layout={FILL_LAYOUT} />
          )}
        </Pressable>
      </View>
      <GroupedSection key="about">
        <BotTextField
          label={m(msg("Name"))}
          value={name}
          onChange={setName}
          maxLength={40}
          disabled={busy}
        />
        <BotValueRow
          label={m(msg("Kind of animal"))}
          value={m(PET_SPECIES_LABELS[species])}
          chevron="down"
          disabled={busy}
          menu={
            <MenuOverlay
              accessibilityTitle={m(
                msg`Kind of animal, ${{ value: m(PET_SPECIES_LABELS[species]) }}`,
              )}
              items={BOT_PET_SPECIES.map((candidate) => ({
                id: candidate,
                title: m(PET_SPECIES_LABELS[candidate]),
                group: "",
                on: candidate === species,
              }))}
              onSelect={(id) => {
                const next = BOT_PET_SPECIES.find((candidate) => candidate === id);
                if (next !== undefined) setSpecies(next);
              }}
            />
          }
        />
      </GroupedSection>
      <GroupedSection
        key="machines"
        title={m(msg("Drawn on"))}
        {...(machineId !== environmentId && machineLabel !== null
          ? { footer: m(msg`Only bots on ${{ machine: machineLabel }} can use this pet.`) }
          : {})}
      >
        {machines.map((machine) => (
          <MachineRow
            key={machine.environmentId}
            machine={machine}
            selected={machine.environmentId === machineId}
            disabled={busy}
            onPress={() => setMachineId(machine.environmentId)}
          />
        ))}
      </GroupedSection>
      {error === null ? null : <StudioError key="error" error={error} />}
      {busy ? (
        <PhotoUploadProgress
          key="upload"
          progress={stage === "creating" ? 1 : upload?.status === "uploading" ? upload.progress : 0}
        />
      ) : null}
      <Button
        key="submit"
        label={m(msg("Draw my pet"))}
        tone="primary"
        fullWidth
        disabled={!canCreate || unavailable !== null || photo === null || name.trim() === ""}
        loading={busy}
        onPress={() => void submit()}
      />
    </BotScreen>
  );
}

/** Teaches a pet a new motion it can play, and lets learned ones go. */
export function BotTeachMotionScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const params = useRoute().params as BotRoutes["BotTeachMotion"];
  const { environmentId } = params;
  const petId = BotPetId.make(params.petId);
  const pet = useBotPet(environmentId, petId);
  const starters = botPetStarterMotions(useBotPetList(environmentId), petId);
  const active = useBotScreenActive();
  const [motion, setMotion] = useState("");
  const motionInput = useRef<TextInputRef>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | Msg | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [playing, setPlaying] = useState<{ readonly state: string; readonly key: number } | null>(
    null,
  );
  const jobs = useBotPetJobs(environmentId, petId);
  const activeJob = (kind: BotPetJob["kind"]) =>
    jobs.find((job) => job.kind === kind && job.petId === petId && isBotPetJobActive(job)) ?? null;
  // A motion the bot asked for in chat shows here too, not only one taught from this screen.
  const started = useAllPetJobs(environmentId).find((candidate) => candidate.id === jobId);
  const job = started ?? activeJob("learn-motion");
  const petDrawing = activeJob("create-pet");
  const missing = pet.missing?.length ?? 0;
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const atLimit = pet.learned.length >= BOT_PET_MAX_LEARNED_STATES;
  const drawing = job !== null && job.status !== "ready" && job.status !== "failed";

  const fillMotion = (text: string) => {
    motionInput.current?.setText(text);
    setMotion(text);
  };
  const submit = async () => {
    if (motion.trim() === "" || atLimit || busy) return;
    setBusy(true);
    setError(null);
    const result = await runAtomCommand(
      appAtomRegistry,
      botPetEnvironment.learnMotion,
      { environmentId, input: { petId, motion: motion.trim() } },
      QUIET,
    );
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    fillMotion("");
    setJobId(result.value.id);
  };
  const drawRest = async () => {
    setBusy(true);
    setError(null);
    const result = await runAtomCommand(
      appAtomRegistry,
      botPetEnvironment.drawMissing,
      { environmentId, input: { petId } },
      QUIET,
    );
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
    }
  };
  const remove = async (stateId: string) => {
    const confirmed = await confirm({
      title: m(msg("Forget this motion?")),
      message: botPetMotionLabel(stateId),
      confirmText: m(msg("Forget")),
      destructive: true,
    });
    if (!confirmed) return;
    const result = await runAtomCommand(
      appAtomRegistry,
      botPetEnvironment.forgetMotion,
      { environmentId, input: { petId, stateId } },
      QUIET,
    );
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
    }
  };

  return (
    <BotScreen title={m(msg("Teach a motion"))} lazy>
      <View
        key="pet"
        layout={{
          alignItems: "center",
          gap: 12,
          paddingTop: rem(1.5),
          paddingBottom: rem(1.5),
        }}
        style={{ background: theme.groupedCard, cornerRadius: CARD_RADIUS }}
      >
        <BotPetAvatar
          pet={pet}
          state={playing?.state ?? "idle"}
          size={128}
          motion={active ? "auto" : "still"}
          once={playing !== null}
          replayKey={playing?.key ?? 0}
        />
        <Text fontSize={size("footnote")} color={theme.muted}>
          {m(pet.label)}
        </Text>
      </View>
      {petDrawing !== null ? (
        <PetJobProgress key="drawing" environmentId={environmentId} job={petDrawing} />
      ) : missing > 0 ? (
        <View key="missing" layout={{ gap: 8 }}>
          <Text
            fontSize={size("footnote")}
            color={theme.muted}
            numberOfLines={0}
            layout={{ paddingLeft: 4, paddingRight: 4 }}
          >
            {m(msg`${{ count: missing }} motions not drawn yet`)}
          </Text>
          <Button
            label={m(msg("Draw them"))}
            compact
            disabled={!canTeach || busy}
            onPress={() => void drawRest()}
          />
        </View>
      ) : null}
      {pet.learned.length > 0 ? (
        <View key="learned" layout={{ gap: 8 }}>
          <Text
            fontSize={size("footnote")}
            fontWeight="medium"
            color={theme.muted}
            layout={{ paddingLeft: rem(0.5) }}
          >
            {m(msg("Learned"))}
          </Text>
          <View layout={CHIP_ROW_LAYOUT}>
            {pet.learned.map((stateId) => (
              <ContextMenu
                key={stateId}
                items={[{ id: "forget", title: m(msg("Forget")), destructive: true }]}
                onSelect={() => void remove(stateId)}
              >
                <BotFormChip
                  label={botPetMotionLabel(stateId)}
                  selected={playing?.state === stateId}
                  onPress={() =>
                    setPlaying((current) => ({ state: stateId, key: (current?.key ?? 0) + 1 }))
                  }
                />
              </ContextMenu>
            ))}
          </View>
        </View>
      ) : null}
      <GroupedSection
        key="motion"
        {...(atLimit
          ? {
              footer: m(
                msg`A pet can learn at most ${{ count: BOT_PET_MAX_LEARNED_STATES }} motions. Long press one to forget it.`,
              ),
            }
          : {})}
      >
        <BotTextField
          label={m(msg("New motion"))}
          value={motion}
          onChange={setMotion}
          maxLength={80}
          placeholder={m(msg("Does a little dance"))}
          disabled={drawing || atLimit}
          inputRef={motionInput}
        />
      </GroupedSection>
      {atLimit || starters.length === 0 ? null : (
        <View key="starters" layout={CHIP_ROW_LAYOUT}>
          {starters.map((starter) => (
            <BotFormChip
              key={starter}
              label={starter}
              selected={motion === starter}
              disabled={drawing}
              onPress={() => fillMotion(starter)}
            />
          ))}
        </View>
      )}
      {error === null ? null : <StudioError key="error" error={error} />}
      {job === null ? null : <PetJobProgress key="job" environmentId={environmentId} job={job} />}
      <Button
        key="submit"
        label={m(msg("Teach it"))}
        tone="primary"
        fullWidth
        disabled={!canTeach || motion.trim() === "" || atLimit || drawing}
        loading={busy}
        onPress={() => void submit()}
      />
    </BotScreen>
  );
}
