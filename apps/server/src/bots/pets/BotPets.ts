import {
  BOT_PET_CELL_SIZE,
  BOT_PET_BASE_STATES,
  BUILT_IN_BOT_PET_SHEET_STATES,
  learnedBotPetStates,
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
  botPetMotionMoods,
  botPetStateIdFromMotion,
  builtInBotPetSheetPath,
  isBotPetJobActive,
  isBotPetJobCancellable,
  isBuiltInBotPetId,
  type BotPetCreateInput,
  type BotPetDeleteInput,
  type BotPetDrawMissingInput,
  type BotPetDrawingAvailability,
  type BotPetDrawnWith,
  type BotPetForgetMotionInput,
  type BotPetJob,
  type BotPetJobFailure,
  type BotPetLearnMotionInput,
  type BotPetListResult,
  type BotPetMood,
  type BotPetSpecies,
  type ImageGenerationFailedError,
} from "@t3tools/contracts/botPets";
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
  partialPetStates,
  sheetStates,
  type PetSheetInvalidError,
  type RgbaImage,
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

/** Draws one image, and says which provider, model and effort draw it. */
export interface BotPetDrawer {
  readonly generate: ProviderImageGeneration["generate"];
  readonly drawnWith: Effect.Effect<BotPetDrawnWith>;
}

/** Finds which Codex instance can draw. Codex is the only provider with image generation. */
export class BotPetImageGeneration extends Context.Service<
  BotPetImageGeneration,
  {
    readonly resolve: Effect.Effect<BotPetDrawer, ImageGenerationUnavailableError>;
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
        const imageGeneration = instance.imageGeneration;
        if (!instance.enabled || imageGeneration === undefined) continue;
        const snapshot = yield* instance.snapshot.getSnapshot;
        if (!snapshot.installed) continue;
        if (snapshot.auth.status !== "authenticated") {
          if (closest === "no-codex") closest = "signed-out";
          continue;
        }
        const available = yield* imageGeneration.checkAvailable.pipe(
          Effect.as(true),
          Effect.orElseSucceed(() => false),
        );
        if (!available) {
          closest = "image-generation-off";
          continue;
        }
        const drawer: BotPetDrawer = {
          generate: imageGeneration.generate,
          drawnWith: Effect.gen(function* () {
            const { model, reasoningEffort } = yield* imageGeneration.runSettings;
            const current = yield* instance.snapshot.getSnapshot;
            const modelName =
              model === undefined
                ? undefined
                : (current.models.find((candidate) => candidate.slug === model)?.name ?? model);
            return {
              provider: instance.displayName ?? current.displayName ?? "Codex",
              ...(modelName === undefined ? {} : { model: modelName }),
              reasoningEffort,
            };
          }),
        };
        return drawer;
      }
      return closest;
    });
    return BotPetImageGeneration.of({
      resolve: find.pipe(
        Effect.filterOrFail(
          (found): found is BotPetDrawer => typeof found !== "string",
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
    /**
     * Draws the base states a custom pet is still missing, one job per pet at a time: asking
     * while one is on its way returns that one.
     */
    readonly drawMissing: (
      input: BotPetDrawMissingInput,
    ) => Effect.Effect<
      BotPetJob,
      ImageGenerationUnavailableError | BotPetNotFoundError | BotPetStorageError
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
    readonly jobId: string;
    readonly generator: BotPetDrawer;
    readonly prompt: string;
    readonly imagePaths: ReadonlyArray<string>;
    readonly cwd: string;
    readonly rawPath: string;
  }) {
    for (let attempt = 1; ; attempt += 1) {
      yield* updateJob(input.jobId, { currentImage: { startedAt: yield* now, attempt } });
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
    job: Pick<BotPetJob, "kind" | "petId" | "label" | "states"> & {
      readonly total: number;
      readonly drawer: BotPetDrawer;
    },
    run: (
      jobId: string,
      stagingDir: string,
    ) => Effect.Effect<Partial<BotPetJob>, JobError, FileServices>,
  ) {
    const id = yield* shortId;
    const stagingDir = path.join(stagingRoot, id);
    yield* fileSystem.makeDirectory(stagingDir, { recursive: true }).pipe(storage("write"));
    const createdAt = yield* now;
    const queued: BotPetJob = {
      id,
      kind: job.kind,
      petId: job.petId,
      label: job.label,
      ...(job.states === undefined ? {} : { states: job.states }),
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
    const attempt = Effect.all([now, job.drawer.drawnWith]).pipe(
      Effect.flatMap(([startedAt, drawnWith]) =>
        updateJob(id, { status: "generating", startedAt, drawnWith }),
      ),
      Effect.andThen(run(id, stagingDir)),
      Effect.ensuring(removeStaging),
      Effect.flatMap((patch) => updateJob(id, { ...patch, status: "ready" })),
      Effect.catchCause((cause) => {
        const interrupted = Cause.hasInterruptsOnly(cause);
        const error = Option.getOrUndefined(Cause.findErrorOption(cause));
        const drawFailure = error?._tag === "ImageGenerationFailedError" ? error.reason : undefined;
        const failureDetail =
          error?._tag === "ImageGenerationFailedError"
            ? error.detail
            : error?._tag === "PetSheetInvalidError"
              ? error.message
              : undefined;
        return updateJob(id, {
          status: "failed",
          failure: interrupted ? "interrupted" : error === undefined ? "storage" : failureOf(error),
          ...(error?._tag === "ImageGenerationFailedError" && error.stage === "timeout"
            ? { timedOut: true }
            : {}),
          ...(drawFailure === undefined ? {} : { drawFailure }),
          ...(failureDetail === undefined ? {} : { failureDetail }),
        }).pipe(
          Effect.andThen(
            interrupted
              ? Effect.void
              : Effect.logWarning("Bot pet job failed", {
                  jobId: id,
                  drawFailure,
                  failureDetail,
                  cause,
                }),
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

  /**
   * Draws a custom pet's missing base states in order, committing each to the pet as it lands,
   * so bots using the pet get each motion as soon as it is drawn.
   */
  const drawMissingStates =
    (petId: BotPetId, generator: BotPetDrawer) => (jobId: string, stagingDir: string) =>
      Effect.gen(function* () {
        const found = yield* readRecord(petId);
        if (found?.kind !== "custom") return yield* new BotPetNotFoundError({ petId });
        const { directory, record } = found;
        // Read when the job's turn comes: an earlier job may have drawn some since it was asked.
        const states = record.missing ?? [];
        yield* updateJob(jobId, { states, progress: { done: 0, total: states.length } });
        const photo = (yield* fileSystem.readDirectory(directory).pipe(storage("read")))
          .filter((name) => name.startsWith("photo"))
          .map((name) => path.join(directory, name))[0];
        if (photo === undefined) {
          return yield* new BotPetStorageError({ operation: "read", cause: "The photo is gone." });
        }
        const rawDir = path.join(directory, "raw");
        const idleRaw = path.join(rawDir, "idle.png");
        const cut = new Map<string, ReadonlyArray<RgbaImage>>();
        for (const [index, stateId] of states.entries()) {
          // Every state after idle is shown idle, so the pet keeps one look and size.
          const hasStyleReference =
            stateId !== "idle" &&
            (yield* fileSystem.exists(idleRaw).pipe(Effect.orElseSucceed(() => false)));
          const rawPath = path.join(stagingDir, `${stateId}.png`);
          cut.set(
            stateId,
            yield* generateState({
              jobId,
              generator,
              prompt: photoPetStatePrompt({
                species: record.species,
                state: { id: stateId, description: PET_STATE_DESCRIPTIONS[stateId] ?? stateId },
                hasStyleReference,
              }),
              imagePaths: hasStyleReference ? [photo, idleRaw] : [photo],
              cwd: stagingDir,
              rawPath,
            }),
          );
          // A cancel never lands mid-commit, so the pet is never half written.
          yield* petFiles.withPermits(1)(
            Effect.gen(function* () {
              const latest = yield* readRecord(petId);
              if (latest?.kind !== "custom") return yield* new BotPetNotFoundError({ petId });
              yield* fileSystem
                .copyFile(rawPath, path.join(rawDir, `${stateId}.png`))
                .pipe(storage("write"));
              const missing = (latest.record.missing ?? []).filter((state) => state !== stateId);
              // The whole pet is laid out again from its raw images, so every state keeps one scale.
              const drawn = new Map<string, ReadonlyArray<RgbaImage>>();
              for (const state of latest.record.states) {
                const base = (BOT_PET_BASE_STATES as ReadonlyArray<string>).includes(state);
                if (!base || missing.includes(state)) continue;
                const frames =
                  cut.get(state) ??
                  (yield* readPng(path.join(rawDir, `${state}.png`)).pipe(
                    Effect.flatMap((raw) => cutFrames(raw, { columns: 2, rows: 2 })),
                  ));
                cut.set(state, frames);
                drawn.set(state, frames);
              }
              const base = partialPetStates(drawn);
              // Learned motions keep the frames they have on the current sheet.
              const current = latest.record.states.every((state) => base.has(state))
                ? []
                : yield* sheetStates(
                    yield* readPng(path.join(latest.directory, latest.record.sheet)),
                    latest.record.states.length,
                  );
              yield* commitSheet({
                petId,
                found: latest,
                states: latest.record.states,
                frames: latest.record.states.map(
                  (state, index) => base.get(state) ?? current[index]!,
                ),
                stagingDir,
                missing,
              });
            }).pipe(Effect.uninterruptible),
          );
          yield* updateJob(jobId, { progress: { done: index + 1, total: states.length } });
        }
        return {};
      });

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
    const createdAt = yield* now;
    const sheet = `sheet-${yield* shortId}.png`;
    const missing = [...BOT_PET_BASE_STATES];
    const pet: CustomBotPet = {
      id: petId,
      label: input.name,
      species: input.species,
      sheet,
      columns: BOT_PET_COLUMNS,
      states: [...BOT_PET_BASE_STATES],
      missing,
      createdAt,
      updatedAt: createdAt,
    };
    // The pet exists before any of it is drawn, so a bot can use it right away.
    const buildDir = path.join(stagingRoot, `new-${petId}`);
    yield* Effect.gen(function* () {
      yield* fileSystem.makeDirectory(path.join(buildDir, "raw"), { recursive: true });
      // Pending uploads expire, so the photo is kept with the pet.
      yield* fileSystem.copyFile(
        photoPath,
        path.join(buildDir, `photo${attachmentFileExtension(photoPath)}`),
      );
      yield* fileSystem.writeFile(
        path.join(buildDir, sheet),
        encodePng(assembleSheet([...partialPetStates(new Map()).values()])),
      );
      yield* fileSystem.writeFileString(path.join(buildDir, PET_FILE), encodeCustomPet(pet));
      yield* petFiles.withPermits(1)(fileSystem.rename(buildDir, path.join(petsDir, petId)));
    }).pipe(
      storage("write"),
      Effect.onError(() => fileSystem.remove(buildDir, { recursive: true }).pipe(Effect.ignore)),
    );
    yield* fileSystem.remove(photoPath).pipe(Effect.ignore);
    return yield* startJob(
      {
        kind: "create-pet",
        petId,
        label: input.name,
        states: missing,
        total: missing.length,
        drawer: generator,
      },
      drawMissingStates(petId, generator),
    );
  }, provide);

  const drawMissing = Effect.fn("BotPets.drawMissing")(function* (input: BotPetDrawMissingInput) {
    const generator = yield* imageGeneration.resolve;
    const found = yield* readRecord(input.petId);
    if (found?.kind !== "custom") return yield* new BotPetNotFoundError({ petId: input.petId });
    const active = (yield* SubscriptionRef.get(jobs)).find(
      (job) => job.kind === "create-pet" && job.petId === input.petId && isBotPetJobActive(job),
    );
    if (active !== undefined) return active;
    const missing = found.record.missing ?? [];
    return yield* startJob(
      {
        kind: "create-pet",
        petId: input.petId,
        label: found.record.label,
        states: missing,
        total: missing.length,
        drawer: generator,
      },
      drawMissingStates(input.petId, generator),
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
    isBuiltInBotPetId(petId) ? states.length : learnedBotPetStates(states).length;

  /** Replaces a pet's sheet and record. The record's rename is the single commit point. */
  const commitSheet = Effect.fn("BotPets.commitSheet")(function* (input: {
    readonly petId: BotPetId;
    readonly found: PetRecord | null;
    readonly states: ReadonlyArray<string>;
    readonly frames: ReadonlyArray<ReadonlyArray<RgbaImage>>;
    readonly stagingDir: string;
    /** A custom pet's base states still to draw. Absent: unchanged. */
    readonly missing?: ReadonlyArray<string>;
    /** Moods of a motion this commit adds; kept moods of forgotten motions are dropped. */
    readonly addMoods?: Readonly<Record<string, ReadonlyArray<BotPetMood>>>;
  }) {
    const directory = path.join(petsDir, input.petId);
    const updatedAt = yield* now;
    const moods = {
      ...Object.fromEntries(
        Object.entries(input.found?.record.moods ?? {}).filter(([state]) =>
          input.states.includes(state),
        ),
      ),
      ...input.addMoods,
    };
    const moodsField = Object.keys(moods).length > 0 ? { moods } : {};
    const sheet = `${input.found?.kind === "custom" ? "sheet" : "overlay"}-${yield* shortId}.png`;
    yield* fileSystem.makeDirectory(directory, { recursive: true }).pipe(storage("write"));
    const stagedSheet = path.join(input.stagingDir, sheet);
    if (input.states.length > 0) yield* writePng(stagedSheet, assembleSheet(input.frames));
    const customRecord = (record: CustomBotPet): CustomBotPet => {
      const { missing: previous, moods: _replaced, ...rest } = record;
      const missing = input.missing ?? previous ?? [];
      return {
        ...rest,
        sheet,
        states: input.states,
        ...(missing.length > 0 ? { missing } : {}),
        ...moodsField,
        updatedAt,
      };
    };
    const [recordFile, contents] =
      input.found?.kind === "custom"
        ? [PET_FILE, encodeCustomPet(customRecord(input.found.record))]
        : [
            OVERLAY_FILE,
            encodeOverlay({
              petId: input.petId,
              sheet,
              columns: BOT_PET_COLUMNS,
              states: input.states,
              ...moodsField,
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
        {
          kind: "learn-motion",
          petId: input.petId,
          label: input.motion,
          total: 1,
          drawer: generator,
        },
        (jobId, stagingDir) =>
          Effect.gen(function* () {
            const reference = path.join(stagingDir, "reference.png");
            // The model is shown the pet as it is drawn when this job's turn comes, on the magenta
            // it is asked to draw on: a new pet may still have been drawing when it was asked.
            const found = isBuiltInBotPetId(input.petId) ? null : yield* readRecord(input.petId);
            const source =
              referenceSheet ??
              (found?.kind === "custom" ? path.join(found.directory, found.record.sheet) : null);
            if (source !== null) yield* writePng(reference, onMagenta(yield* readPng(source)));
            const customDir = current.found?.kind === "custom" ? current.found.directory : null;
            const photo =
              customDir === null
                ? undefined
                : (yield* fileSystem.readDirectory(customDir).pipe(storage("read")))
                    .filter((name) => name.startsWith("photo"))
                    .map((name) => path.join(customDir, name))[0];
            const cut = yield* generateState({
              jobId,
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
                const taken = [...BUILT_IN_BOT_PET_SHEET_STATES, ...latest.states];
                const stateId = botPetStateIdFromMotion(input.motion, taken);
                yield* commitSheet({
                  petId: input.petId,
                  found: latest.found,
                  states: [...latest.states, stateId],
                  frames: [...latest.frames, frames],
                  stagingDir,
                  addMoods: { [stateId]: input.moods ?? botPetMotionMoods(stateId) },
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

  const remove = Effect.fn("BotPets.delete")(function* (input: BotPetDeleteInput) {
    // A drawing still on its way would fail on a pet that is gone.
    yield* cancelJobs({ petId: input.petId }).pipe(Effect.ignore);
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

  yield* Queue.take(queue).pipe(Effect.flatten, Effect.forever, Effect.forkScoped);

  return BotPets.of({
    list,
    create,
    drawMissing,
    learnMotion,
    forgetMotion,
    delete: remove,
    cancelJobs,
    jobs: SubscriptionRef.changes(jobs),
    drawingAvailability: imageGeneration.availability,
  });
});

export const layer = Layer.effect(BotPets, make);
