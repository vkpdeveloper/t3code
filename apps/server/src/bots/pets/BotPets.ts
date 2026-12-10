import {
  BOT_PET_CELL_SIZE,
  BOT_PET_BASE_STATES,
  BOT_PET_COLUMNS,
  BOT_PET_MAX_LEARNED_STATES,
  BUILT_IN_BOT_PET_IDS,
  BotPetId,
  BotPetJobNotFoundError,
  BotPetLearnedStateLimitError,
  BotPetNotFoundError,
  BotPetOverlay,
  BotPetPhotoNotFoundError,
  BotPetStateNotFoundError,
  BotPetStorageError,
  CustomBotPet,
  ImageGenerationUnavailableError,
  botPetStateIdFromMotion,
  builtInBotPetSheetPath,
  isBotPetJobCancellable,
  isBuiltInBotPetId,
  type BotPetCreateInput,
  type BotPetDeleteInput,
  type BotPetDrawingAvailability,
  type BotPetForgetMotionInput,
  type BotPetJob,
  type BotPetJobFailure,
  type BotPetLearnMotionInput,
  type BotPetListResult,
  type BotPetSpecies,
  type ImageGenerationFailedError,
} from "@t3tools/contracts";
import type { ProviderImageGeneration } from "@t3tools/provider-core/server/driver";
import { randomUuidV4 } from "@t3tools/provider-core/server/randomUuid";
import * as Cause from "effect/Cause";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Deferred from "effect/Deferred";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Queue from "effect/Queue";
import * as Result from "effect/Result";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as SubscriptionRef from "effect/SubscriptionRef";

import {
  attachmentFileExtension,
  parseThreadSegmentFromAttachmentId,
  PENDING_ATTACHMENT_THREAD_SEGMENT,
  resolveAttachmentPathById,
} from "../../attachmentStore.ts";
import * as ServerConfig from "../../config.ts";
import * as ProviderInstanceRegistry from "../../provider/ProviderInstanceRegistry.ts";
import { PET_STATE_DESCRIPTIONS, learnMotionPrompt, photoPetStatePrompt } from "./petPrompts.ts";
import {
  assembleSheet,
  cutFrames,
  decodePng,
  encodePng,
  layoutStates,
  onMagenta,
  sheetStates,
  type PetSheetInvalidError,
  type RgbaImage,
  type StateFrames,
} from "./PetSheet.ts";

const STAGING_DIR = ".staging";
const PET_FILE = "pet.json";
const OVERLAY_FILE = "overlay.json";
const KEPT_JOBS = 20;
// Image models sometimes draw a frame over a cell edge; one retry usually fixes it.
const GENERATION_ATTEMPTS = 2;

const CustomBotPetJson = Schema.fromJsonString(CustomBotPet);
const BotPetOverlayJson = Schema.fromJsonString(BotPetOverlay);
const decodeCustomPet = Schema.decodeUnknownOption(CustomBotPetJson);
const decodeOverlay = Schema.decodeUnknownOption(BotPetOverlayJson);
const encodeCustomPet = Schema.encodeSync(CustomBotPetJson);
const encodeOverlay = Schema.encodeSync(BotPetOverlayJson);
const decodePetId = Schema.decodeOption(BotPetId);

/** Finds which Codex instance can draw. Codex is the only provider with image generation. */
export class BotPetImageGeneration extends Context.Service<
  BotPetImageGeneration,
  {
    readonly resolve: Effect.Effect<ProviderImageGeneration, ImageGenerationUnavailableError>;
    readonly availability: Effect.Effect<BotPetDrawingAvailability>;
  }
>()("t3/bots/pets/BotPets/BotPetImageGeneration") {}

export const layerImageGenerationFromProviders = Layer.effect(
  BotPetImageGeneration,
  Effect.gen(function* () {
    const providers = yield* ProviderInstanceRegistry.ProviderInstanceRegistry;
    // A drawing Codex, or the closest any instance came: set up, then signed in, then image tool on.
    const find = Effect.gen(function* () {
      let closest: Exclude<BotPetDrawingAvailability, "available"> = "no-codex";
      for (const instance of yield* providers.listInstances) {
        if (!instance.enabled || instance.imageGeneration === undefined) continue;
        const snapshot = yield* instance.snapshot.getSnapshot;
        if (!snapshot.installed) continue;
        if (snapshot.auth.status !== "authenticated") {
          if (closest === "no-codex") closest = "signed-out";
          continue;
        }
        const available = yield* instance.imageGeneration.checkAvailable.pipe(
          Effect.as(true),
          Effect.orElseSucceed(() => false),
        );
        if (available) return instance.imageGeneration;
        closest = "image-generation-off";
      }
      return closest;
    });
    return BotPetImageGeneration.of({
      resolve: find.pipe(
        Effect.filterOrFail(
          (found): found is ProviderImageGeneration => typeof found !== "string",
          () => new ImageGenerationUnavailableError(),
        ),
        Effect.withSpan("BotPetImageGeneration.resolve"),
      ),
      availability: find.pipe(
        Effect.map((found) => (typeof found === "string" ? found : "available")),
        Effect.withSpan("BotPetImageGeneration.availability"),
      ),
    });
  }),
);

type JobError =
  | ImageGenerationUnavailableError
  | ImageGenerationFailedError
  | PetSheetInvalidError
  | BotPetLearnedStateLimitError
  | BotPetNotFoundError
  | BotPetStorageError;

const failureOf = (error: JobError): BotPetJobFailure => {
  switch (error._tag) {
    case "ImageGenerationUnavailableError":
      return "image-generation-unavailable";
    case "ImageGenerationFailedError":
      return "image-generation-failed";
    case "PetSheetInvalidError":
      return "invalid-art";
    case "BotPetLearnedStateLimitError":
      return "learned-state-limit";
    case "BotPetNotFoundError":
      return "pet-not-found";
    case "BotPetStorageError":
      return "storage";
  }
};

const storage =
  (operation: BotPetStorageError["operation"]) =>
  <A, E, R>(effect: Effect.Effect<A, E, R>) =>
    effect.pipe(Effect.mapError((cause) => new BotPetStorageError({ operation, cause })));

export const botPetsDir = (
  config: Pick<ServerConfig.ServerConfig["Service"], "baseDir">,
  path: Path.Path,
) => path.join(config.baseDir, "bots", "pets");

/** A pet's own record: a custom pet's `pet.json`, or a built-in pet's learned-motion overlay. */
const readRecord = Effect.fn("BotPets.readRecord")(function* (petId: BotPetId) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const directory = path.join(botPetsDir(yield* ServerConfig.ServerConfig, path), petId);
  const read = (file: string) =>
    fileSystem.readFileString(path.join(directory, file)).pipe(Effect.option);
  if (isBuiltInBotPetId(petId)) {
    const overlay = Option.flatMap(yield* read(OVERLAY_FILE), decodeOverlay);
    return Option.isSome(overlay)
      ? ({ kind: "overlay", directory, record: overlay.value } as const)
      : null;
  }
  const pet = Option.flatMap(yield* read(PET_FILE), decodeCustomPet);
  return Option.isSome(pet) ? ({ kind: "custom", directory, record: pet.value } as const) : null;
});

type FileServices = FileSystem.FileSystem | Path.Path | ServerConfig.ServerConfig;

type PetRecord = NonNullable<Effect.Success<ReturnType<typeof readRecord>>>;

/** The sheet file the asset route serves for `petId`, or null. */
export const findBotPetSheet = Effect.fn("BotPets.findSheet")(function* (petId: BotPetId) {
  const path = yield* Path.Path;
  const found = yield* readRecord(petId);
  return found === null
    ? null
    : { path: path.join(found.directory, found.record.sheet), fileName: found.record.sheet };
});

export class BotPets extends Context.Service<
  BotPets,
  {
    readonly list: Effect.Effect<BotPetListResult, BotPetStorageError>;
    readonly create: (
      input: BotPetCreateInput,
    ) => Effect.Effect<
      BotPetJob,
      ImageGenerationUnavailableError | BotPetPhotoNotFoundError | BotPetStorageError
    >;
    readonly learnMotion: (
      input: BotPetLearnMotionInput,
    ) => Effect.Effect<
      BotPetJob,
      | ImageGenerationUnavailableError
      | BotPetNotFoundError
      | BotPetLearnedStateLimitError
      | BotPetStorageError
    >;
    readonly forgetMotion: (
      input: BotPetForgetMotionInput,
    ) => Effect.Effect<void, BotPetNotFoundError | BotPetStateNotFoundError | BotPetStorageError>;
    /** Deletes a custom pet, or forgets every motion a built-in pet learned. */
    readonly delete: (
      input: BotPetDeleteInput,
    ) => Effect.Effect<void, BotPetNotFoundError | BotPetStorageError>;
    /**
     * Stops queued or drawing jobs, by id or every one for a pet, and drops them from the list.
     * A drawing job's Codex run is killed. One that is finishing up is past stopping. Fails when
     * nothing matched.
     */
    readonly cancelJobs: (
      match: { readonly jobId: string } | { readonly petId: BotPetId },
    ) => Effect.Effect<ReadonlyArray<BotPetJob>, BotPetJobNotFoundError>;
    readonly jobs: Stream.Stream<ReadonlyArray<BotPetJob>>;
    readonly drawingAvailability: Effect.Effect<BotPetDrawingAvailability>;
  }
>()("t3/bots/pets/BotPets") {}

const make = Effect.gen(function* () {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const config = yield* ServerConfig.ServerConfig;
  const imageGeneration = yield* BotPetImageGeneration;
  const petsDir = botPetsDir(config, path);
  const stagingRoot = path.join(petsDir, STAGING_DIR);
  const jobs = yield* SubscriptionRef.make<ReadonlyArray<BotPetJob>>([]);
  const queue = yield* Queue.unbounded<Effect.Effect<void>>();
  // Completing a job's signal stops it, whether it still waits in line or is drawing.
  const cancelSignals = new Map<string, Deferred.Deferred<void>>();
  // Every change to a pet's files holds this, so a forget cannot interleave with a learn's commit.
  const petFiles = yield* Semaphore.make(1);
  const context = yield* Effect.context<FileServices>();
  const provide = Effect.provideContext(context);

  // Anything still staged was left by a run the server did not finish.
  yield* fileSystem.remove(stagingRoot, { recursive: true }).pipe(Effect.ignore);

  const now = Effect.map(DateTime.now, DateTime.formatIso);
  const shortId = Effect.map(randomUuidV4, (uuid) => uuid.replaceAll("-", "").slice(0, 12));

  const updateJob = (id: string, patch: Partial<BotPetJob>) =>
    Effect.flatMap(now, (updatedAt) =>
      SubscriptionRef.update(jobs, (list) =>
        list.map((job) => (job.id === id ? { ...job, ...patch, updatedAt } : job)),
      ),
    );

  const writePng = (filePath: string, image: RgbaImage) =>
    fileSystem.writeFile(filePath, encodePng(image)).pipe(storage("write"));

  const readPng = (filePath: string) =>
    fileSystem.readFile(filePath).pipe(storage("read"), Effect.flatMap(decodePng));

  const builtInSheetPath = Effect.fn("BotPets.builtInSheetPath")(function* (
    petId: (typeof BUILT_IN_BOT_PET_IDS)[number],
  ) {
    const staticDir =
      config.staticDir ?? (config.devUrl ? yield* ServerConfig.resolveStaticDir() : undefined);
    const candidates = [
      staticDir,
      // A dev server serves the web app from source, so its public folder holds the sheets.
      path.resolve(import.meta.dirname, "../../../../web/public"),
    ].filter((candidate) => candidate !== undefined);
    for (const directory of candidates) {
      const candidate = path.join(directory, builtInBotPetSheetPath(petId));
      if (yield* fileSystem.exists(candidate).pipe(Effect.orElseSucceed(() => false))) {
        return candidate;
      }
    }
    return null;
  });

  /** Generates one state as a 2 x 2 grid and cuts its 4 frames, retrying once on malformed art. */
  const generateState = Effect.fn("BotPets.generateState")(function* (input: {
    readonly generator: ProviderImageGeneration;
    readonly prompt: string;
    readonly imagePaths: ReadonlyArray<string>;
    readonly cwd: string;
    readonly rawPath: string;
  }) {
    for (let attempt = 1; ; attempt += 1) {
      const bytes = yield* input.generator.generate(input);
      yield* fileSystem.writeFile(input.rawPath, bytes).pipe(storage("write"));
      const frames = yield* decodePng(bytes).pipe(
        Effect.flatMap((raw) => cutFrames(raw, { columns: 2, rows: 2 })),
        Effect.result,
      );
      if (Result.isSuccess(frames)) return frames.success;
      if (attempt >= GENERATION_ATTEMPTS) return yield* frames.failure;
    }
  });

  const startJob = Effect.fn("BotPets.startJob")(function* (
    job: Pick<BotPetJob, "kind" | "petId" | "label"> & { readonly total: number },
    run: (
      jobId: string,
      stagingDir: string,
    ) => Effect.Effect<Partial<BotPetJob>, JobError, FileServices>,
    prepare: (stagingDir: string) => Effect.Effect<void, BotPetStorageError, FileServices>,
  ) {
    const id = yield* shortId;
    const stagingDir = path.join(stagingRoot, id);
    yield* fileSystem.makeDirectory(stagingDir, { recursive: true }).pipe(storage("write"));
    yield* prepare(stagingDir).pipe(
      Effect.onError(() => fileSystem.remove(stagingDir, { recursive: true }).pipe(Effect.ignore)),
    );
    const createdAt = yield* now;
    const queued: BotPetJob = {
      id,
      kind: job.kind,
      petId: job.petId,
      label: job.label,
      status: "queued",
      progress: { done: 0, total: job.total },
      createdAt,
      updatedAt: createdAt,
    };
    const cancelled = yield* Deferred.make<void>();
    cancelSignals.set(id, cancelled);
    yield* SubscriptionRef.update(jobs, (list) => [queued, ...list].slice(0, KEPT_JOBS));
    const removeStaging = fileSystem.remove(stagingDir, { recursive: true }).pipe(Effect.ignore);
    // Staged files go before the status changes, so a failed job has left nothing behind.
    const attempt = Effect.flatMap(now, (startedAt) =>
      updateJob(id, { status: "generating", startedAt }),
    ).pipe(
      Effect.andThen(run(id, stagingDir)),
      Effect.ensuring(removeStaging),
      Effect.flatMap((patch) => updateJob(id, { ...patch, status: "ready" })),
      Effect.catchCause((cause) => {
        const interrupted = Cause.hasInterruptsOnly(cause);
        const error = Option.getOrUndefined(Cause.findErrorOption(cause));
        return updateJob(id, {
          status: "failed",
          failure: interrupted ? "interrupted" : error === undefined ? "storage" : failureOf(error),
          ...(error?._tag === "ImageGenerationFailedError" && error.stage === "timeout"
            ? { timedOut: true }
            : {}),
        }).pipe(
          Effect.andThen(
            interrupted
              ? Effect.void
              : Effect.logWarning("Bot pet job failed", { jobId: id, cause }),
          ),
        );
      }),
    );
    const task = Effect.gen(function* () {
      // A job cancelled while it waited in line never starts.
      if (yield* Deferred.isDone(cancelled)) return;
      // The race waits for the interrupted run's finalizers, so the Codex child is gone after it.
      yield* Effect.raceFirst(attempt, Deferred.await(cancelled));
    }).pipe(
      Effect.ensuring(
        Effect.andThen(
          removeStaging,
          Effect.sync(() => cancelSignals.delete(id)),
        ),
      ),
      provide,
    );
    yield* Queue.offer(queue, task);
    return queued;
  });

  const list = Effect.gen(function* () {
    const names = yield* fileSystem
      .readDirectory(petsDir)
      .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
    const custom: Array<CustomBotPet> = [];
    const overlays: Array<BotPetOverlay> = [];
    for (const name of names.toSorted()) {
      const petId = decodePetId(name);
      if (Option.isNone(petId)) continue;
      const found = yield* readRecord(petId.value);
      if (found?.kind === "custom") custom.push(found.record);
      if (found?.kind === "overlay") overlays.push(found.record);
    }
    return {
      builtIn: BUILT_IN_BOT_PET_IDS.map((id) => BotPetId.make(id)),
      custom,
      overlays,
    };
  }).pipe(Effect.provideContext(context), Effect.withSpan("BotPets.list"));

  const create = Effect.fn("BotPets.create")(function* (input: BotPetCreateInput) {
    const generator = yield* imageGeneration.resolve;
    const photoPath =
      parseThreadSegmentFromAttachmentId(input.photoAttachmentId) ===
      PENDING_ATTACHMENT_THREAD_SEGMENT
        ? resolveAttachmentPathById({
            attachmentsDir: config.attachmentsDir,
            attachmentId: input.photoAttachmentId,
          })
        : null;
    if (
      photoPath === null ||
      !(yield* fileSystem.exists(photoPath).pipe(Effect.orElseSucceed(() => false)))
    ) {
      return yield* new BotPetPhotoNotFoundError();
    }
    const petId = BotPetId.make(`custom-${yield* shortId}`);
    const photoName = `photo${attachmentFileExtension(photoPath)}`;
    const states = BOT_PET_BASE_STATES.map((id) => ({
      id,
      description: PET_STATE_DESCRIPTIONS[id] ?? id,
    }));
    return yield* startJob(
      { kind: "create-pet", petId, label: input.name, total: states.length },
      (jobId, stagingDir) =>
        Effect.gen(function* () {
          const petDir = path.join(stagingDir, petId);
          const rawDir = path.join(petDir, "raw");
          const photo = path.join(petDir, photoName);
          const drawn: Array<StateFrames> = [];
          for (const [index, state] of states.entries()) {
            // Every state after the first is shown the first, so the pet keeps one look and size.
            const first = path.join(rawDir, `${states[0]!.id}.png`);
            const frames = yield* generateState({
              generator,
              prompt: photoPetStatePrompt({
                species: input.species,
                state,
                hasStyleReference: index > 0,
              }),
              imagePaths: index > 0 ? [photo, first] : [photo],
              cwd: stagingDir,
              rawPath: path.join(rawDir, `${state.id}.png`),
            });
            // Each image draws the pet at the same share of its cells.
            drawn.push({ frames, unit: frames[0]!.width });
            yield* updateJob(jobId, { progress: { done: index + 1, total: states.length } });
          }
          yield* updateJob(jobId, { status: "processing" });
          const sheet = `sheet-${yield* shortId}.png`;
          yield* writePng(path.join(petDir, sheet), assembleSheet(layoutStates(drawn)));
          const createdAt = yield* now;
          const pet: CustomBotPet = {
            id: petId,
            label: input.name,
            species: input.species,
            sheet,
            columns: BOT_PET_COLUMNS,
            states: [...BOT_PET_BASE_STATES],
            createdAt,
            updatedAt: createdAt,
          };
          yield* fileSystem
            .writeFileString(path.join(petDir, PET_FILE), encodeCustomPet(pet))
            .pipe(storage("write"));
          yield* petFiles.withPermits(1)(
            fileSystem.rename(petDir, path.join(petsDir, petId)).pipe(storage("write")),
          );
          return {};
        }),
      (stagingDir) =>
        Effect.gen(function* () {
          const petDir = path.join(stagingDir, petId);
          yield* fileSystem.makeDirectory(path.join(petDir, "raw"), { recursive: true });
          // Pending uploads expire, so the photo is kept with the job before it waits in line.
          yield* fileSystem.copyFile(photoPath, path.join(petDir, photoName));
          yield* fileSystem.remove(photoPath).pipe(Effect.ignore);
        }).pipe(storage("write")),
    );
  }, provide);

  /** The learned states of a pet and the sheet they are drawn on. */
  const learnedSheet = Effect.fn("BotPets.learnedSheet")(function* (petId: BotPetId) {
    const found = yield* readRecord(petId);
    if (found === null) {
      return isBuiltInBotPetId(petId)
        ? { found, states: [], frames: [], cellSize: BOT_PET_CELL_SIZE }
        : null;
    }
    const sheet = yield* readPng(path.join(found.directory, found.record.sheet));
    const frames = yield* sheetStates(sheet, found.record.states.length);
    return { found, states: found.record.states, frames, cellSize: sheet.width / BOT_PET_COLUMNS };
  });

  const learnedCount = (petId: BotPetId, states: ReadonlyArray<string>) =>
    isBuiltInBotPetId(petId) ? states.length : states.length - BOT_PET_BASE_STATES.length;

  /** Replaces a pet's sheet and record. The record's rename is the single commit point. */
  const commitSheet = Effect.fn("BotPets.commitSheet")(function* (input: {
    readonly petId: BotPetId;
    readonly found: PetRecord | null;
    readonly states: ReadonlyArray<string>;
    readonly frames: ReadonlyArray<ReadonlyArray<RgbaImage>>;
    readonly stagingDir: string;
  }) {
    const directory = path.join(petsDir, input.petId);
    const updatedAt = yield* now;
    const sheet = `${input.found?.kind === "custom" ? "sheet" : "overlay"}-${yield* shortId}.png`;
    yield* fileSystem.makeDirectory(directory, { recursive: true }).pipe(storage("write"));
    const stagedSheet = path.join(input.stagingDir, sheet);
    if (input.states.length > 0) yield* writePng(stagedSheet, assembleSheet(input.frames));
    const [recordFile, contents] =
      input.found?.kind === "custom"
        ? [
            PET_FILE,
            encodeCustomPet({ ...input.found.record, sheet, states: input.states, updatedAt }),
          ]
        : [
            OVERLAY_FILE,
            encodeOverlay({
              petId: input.petId,
              sheet,
              columns: BOT_PET_COLUMNS,
              states: input.states,
              updatedAt,
            }),
          ];
    const stagedRecord = path.join(input.stagingDir, recordFile);
    yield* fileSystem.writeFileString(stagedRecord, contents).pipe(storage("write"));
    if (input.states.length === 0) {
      // A built-in pet with nothing learned has no overlay at all.
      yield* fileSystem.remove(directory, { recursive: true }).pipe(storage("delete"));
      return;
    }
    const sheetPath = path.join(directory, sheet);
    yield* fileSystem.rename(stagedSheet, sheetPath).pipe(storage("write"));
    yield* fileSystem.rename(stagedRecord, path.join(directory, recordFile)).pipe(
      storage("write"),
      Effect.onError(() => fileSystem.remove(sheetPath).pipe(Effect.ignore)),
    );
    if (input.found !== null) {
      yield* fileSystem.remove(path.join(directory, input.found.record.sheet)).pipe(Effect.ignore);
    }
  });

  const learnMotion = Effect.fn("BotPets.learnMotion")(
    function* (input: BotPetLearnMotionInput) {
      const generator = yield* imageGeneration.resolve;
      const current = yield* learnedSheet(input.petId);
      if (current === null) return yield* new BotPetNotFoundError({ petId: input.petId });
      if (learnedCount(input.petId, current.states) >= BOT_PET_MAX_LEARNED_STATES) {
        return yield* new BotPetLearnedStateLimitError({
          petId: input.petId,
          limit: BOT_PET_MAX_LEARNED_STATES,
        });
      }
      const builtIn = isBuiltInBotPetId(input.petId) ? input.petId : null;
      const referenceSheet = builtIn === null ? null : yield* builtInSheetPath(builtIn);
      if (builtIn !== null && referenceSheet === null) {
        return yield* new BotPetNotFoundError({ petId: input.petId });
      }
      const species: BotPetSpecies =
        builtIn ?? (current.found?.kind === "custom" ? current.found.record.species : "other");
      return yield* startJob(
        { kind: "learn-motion", petId: input.petId, label: input.motion, total: 1 },
        (jobId, stagingDir) =>
          Effect.gen(function* () {
            const reference = path.join(stagingDir, "reference.png");
            const customDir = current.found?.kind === "custom" ? current.found.directory : null;
            const photo =
              customDir === null
                ? undefined
                : (yield* fileSystem.readDirectory(customDir).pipe(storage("read")))
                    .filter((name) => name.startsWith("photo"))
                    .map((name) => path.join(customDir, name))[0];
            const cut = yield* generateState({
              generator,
              prompt: learnMotionPrompt({
                species,
                motion: input.motion,
                hasPhoto: photo !== undefined,
              }),
              imagePaths: photo === undefined ? [reference] : [reference, photo],
              cwd: stagingDir,
              rawPath: path.join(stagingDir, "raw.png"),
            });
            // A learned motion matches the cells of the sheet it joins.
            const frames = layoutStates([{ frames: cut, unit: 1 }], current.cellSize).flat();
            yield* updateJob(jobId, { status: "processing", progress: { done: 1, total: 1 } });
            // A cancel never lands mid-commit, so no motion is half written.
            return yield* petFiles.withPermits(1)(
              Effect.gen(function* () {
                // Read again: the pet may have changed while the image was drawn.
                const latest = yield* learnedSheet(input.petId);
                if (latest === null) return yield* new BotPetNotFoundError({ petId: input.petId });
                if (learnedCount(input.petId, latest.states) >= BOT_PET_MAX_LEARNED_STATES) {
                  return yield* new BotPetLearnedStateLimitError({
                    petId: input.petId,
                    limit: BOT_PET_MAX_LEARNED_STATES,
                  });
                }
                const taken = [...BOT_PET_BASE_STATES, ...latest.states];
                const stateId = botPetStateIdFromMotion(input.motion, taken);
                yield* commitSheet({
                  petId: input.petId,
                  found: latest.found,
                  states: [...latest.states, stateId],
                  frames: [...latest.frames, frames],
                  stagingDir,
                });
                yield* fileSystem
                  .makeDirectory(path.join(petsDir, input.petId, "raw"), { recursive: true })
                  .pipe(
                    Effect.andThen(
                      fileSystem.copyFile(
                        path.join(stagingDir, "raw.png"),
                        path.join(petsDir, input.petId, "raw", `${stateId}.png`),
                      ),
                    ),
                    Effect.ignore,
                  );
                return { stateId };
              }).pipe(Effect.uninterruptible),
            );
          }),
        (stagingDir) =>
          Effect.gen(function* () {
            // The model is shown the pet as it is drawn now, on the magenta it is asked to draw on.
            const source =
              referenceSheet ??
              (current.found?.kind === "custom"
                ? path.join(current.found.directory, current.found.record.sheet)
                : null);
            if (source === null) return;
            const sheet = yield* readPng(source).pipe(
              Effect.catchTags({
                PetSheetInvalidError: (cause) =>
                  Effect.fail(new BotPetStorageError({ operation: "read", cause })),
              }),
            );
            yield* writePng(path.join(stagingDir, "reference.png"), onMagenta(sheet));
          }),
      );
    },
    Effect.catchTags({
      PetSheetInvalidError: (cause) =>
        Effect.fail(new BotPetStorageError({ operation: "read", cause })),
    }),
    provide,
  );

  const forgetMotion = Effect.fn("BotPets.forgetMotion")(function* (
    input: BotPetForgetMotionInput,
  ) {
    yield* petFiles.withPermits(1)(
      Effect.gen(function* () {
        const current = yield* learnedSheet(input.petId);
        if (current?.found == null) return yield* new BotPetNotFoundError({ petId: input.petId });
        const index = current.states.indexOf(input.stateId);
        if (index < 0 || (BOT_PET_BASE_STATES as ReadonlyArray<string>).includes(input.stateId)) {
          return yield* new BotPetStateNotFoundError(input);
        }
        const stagingDir = path.join(stagingRoot, `forget-${yield* shortId}`);
        yield* fileSystem.makeDirectory(stagingDir, { recursive: true }).pipe(storage("write"));
        yield* commitSheet({
          petId: input.petId,
          found: current.found,
          states: current.states.filter((_, stateIndex) => stateIndex !== index),
          frames: current.frames.filter((_, stateIndex) => stateIndex !== index),
          stagingDir,
        }).pipe(
          Effect.ensuring(fileSystem.remove(stagingDir, { recursive: true }).pipe(Effect.ignore)),
        );
      }).pipe(
        Effect.catchTags({
          PetSheetInvalidError: (cause) =>
            Effect.fail(new BotPetStorageError({ operation: "read", cause })),
        }),
      ),
    );
  }, provide);

  const remove = Effect.fn("BotPets.delete")(function* (input: BotPetDeleteInput) {
    yield* petFiles.withPermits(1)(
      Effect.gen(function* () {
        if ((yield* readRecord(input.petId)) === null) {
          return yield* new BotPetNotFoundError({ petId: input.petId });
        }
        // Moved aside first, so the pet disappears at once even if removing its files fails.
        const trash = path.join(stagingRoot, `delete-${yield* shortId}`);
        yield* fileSystem.makeDirectory(stagingRoot, { recursive: true }).pipe(storage("write"));
        yield* fileSystem.rename(path.join(petsDir, input.petId), trash).pipe(storage("delete"));
        yield* fileSystem.remove(trash, { recursive: true }).pipe(Effect.ignore);
      }),
    );
  }, provide);

  const cancelJobs = Effect.fn("BotPets.cancelJobs")(function* (
    match: { readonly jobId: string } | { readonly petId: BotPetId },
  ) {
    const matches = (job: BotPetJob) =>
      isBotPetJobCancellable(job) &&
      ("jobId" in match ? job.id === match.jobId : job.petId === match.petId);
    const cancelled = (yield* SubscriptionRef.get(jobs)).filter(matches);
    if (cancelled.length === 0) return yield* new BotPetJobNotFoundError();
    // Dropped from the list first, so the interrupted run's "failed" update finds nothing.
    yield* SubscriptionRef.update(jobs, (list) => list.filter((job) => !matches(job)));
    for (const job of cancelled) {
      const signal = cancelSignals.get(job.id);
      if (signal !== undefined) yield* Deferred.succeed(signal, undefined);
    }
    return cancelled;
  });

  yield* Queue.take(queue).pipe(Effect.flatten, Effect.forever, Effect.forkScoped);

  return BotPets.of({
    list,
    create,
    learnMotion,
    forgetMotion,
    delete: remove,
    cancelJobs,
    jobs: SubscriptionRef.changes(jobs),
    drawingAvailability: imageGeneration.availability,
  });
});

export const layer = Layer.effect(BotPets, make);
