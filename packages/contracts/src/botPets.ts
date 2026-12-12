import * as Schema from "effect/Schema";
import * as Rpc from "effect/rpc/Rpc";

import { EnvironmentAuthorizationError } from "./auth.ts";
import { IsoDateTime, NonNegativeInt, PositiveInt, TrimmedNonEmptyString } from "./baseSchemas.ts";

/**
 * A pet sheet is one PNG: 8 columns of square cells, each state 4 consecutive frames, two states
 * per row. State `i` sits in row `floor(i / 2)`, columns `(i % 2) * 4` to `+ 3`.
 */
export const BOT_PET_COLUMNS = 8;
export const BOT_PET_FRAMES_PER_STATE = 4;
/** Pixels per frame of a newly made sheet. Older custom sheets have smaller cells. */
export const BOT_PET_CELL_SIZE = 192;
export const BOT_PET_MAX_LEARNED_STATES = 6;

export const BOT_PET_BASE_STATES = [
  "idle",
  "sleeping",
  "greeting",
  "thinking",
  "working",
  "searching",
  "talking",
  "happy",
  "needs-you",
  "oops",
  "calling",
  "answering",
] as const;
export type BotPetBaseState = (typeof BOT_PET_BASE_STATES)[number];

/**
 * Motions only the built-in pets' sheets draw, after the base states: how each gets around (a
 * walk, a hop, a flight or a swim), drawn in place for the desktop pet to play as it moves.
 */
export const BUILT_IN_BOT_PET_MOTIONS = ["walking"] as const;
export type BuiltInBotPetSheetState = BotPetBaseState | (typeof BUILT_IN_BOT_PET_MOTIONS)[number];

/** The states a built-in pet's bundled sheet draws, in its row order. */
export const BUILT_IN_BOT_PET_SHEET_STATES: ReadonlyArray<BuiltInBotPetSheetState> = [
  ...BOT_PET_BASE_STATES,
  ...BUILT_IN_BOT_PET_MOTIONS,
];

/** What a sheet without a state's row (one made before `calling` and `answering`) plays instead. */
export const BOT_PET_STATE_FALLBACKS: Readonly<Partial<Record<string, BotPetBaseState>>> = {
  calling: "searching",
  answering: "greeting",
};

/** A sheet's learned motions: its states that are not drawn with the pet, in order. */
export const learnedBotPetStates = (states: ReadonlyArray<string>): ReadonlyArray<string> =>
  states.filter(
    (state) => !(BUILT_IN_BOT_PET_SHEET_STATES as ReadonlyArray<string>).includes(state),
  );

export const BUILT_IN_BOT_PET_IDS = [
  "cat",
  "dog",
  "guinea-pig",
  "rabbit",
  "hamster",
  "mouse",
  "parrot",
  "goldfish",
] as const;
export type BuiltInBotPetId = (typeof BUILT_IN_BOT_PET_IDS)[number];

export interface BotPetBounds {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

/** Where a pet's art sits in its sheet, in pixels of its `cell`-sized frames. */
export interface BotPetBody {
  readonly cell: number;
  /** The idle frames' opaque bounds and mean opaque area: the resting body. */
  readonly rest: BotPetBounds & { readonly area: number };
  /** The opaque bounds of every frame of every base state, such as a sleeping curl or a wheel. */
  readonly reach: BotPetBounds;
}

/**
 * The bundled sheets' bodies. How much of its cell a resting body fills differs per pet, since
 * the sheet pipeline sizes a pet by its widest motion. Checked against the sheets in
 * `PetSheet.test.ts`.
 */
export const BUILT_IN_BOT_PET_BODIES: Readonly<Record<BuiltInBotPetId, BotPetBody>> = {
  cat: {
    cell: 192,
    rest: { left: 39, top: 16, right: 153, bottom: 182, area: 11202 },
    reach: { left: 19, top: 10, right: 172, bottom: 182 },
  },
  dog: {
    cell: 192,
    rest: { left: 32, top: 14, right: 159, bottom: 182, area: 12887 },
    reach: { left: 10, top: 11, right: 182, bottom: 182 },
  },
  "guinea-pig": {
    cell: 192,
    rest: { left: 11, top: 46, right: 180, bottom: 182, area: 15982 },
    reach: { left: 11, top: 31, right: 180, bottom: 182 },
  },
  rabbit: {
    cell: 192,
    rest: { left: 27, top: 33, right: 164, bottom: 182, area: 13943 },
    reach: { left: 14, top: 23, right: 177, bottom: 182 },
  },
  hamster: {
    cell: 192,
    rest: { left: 27, top: 26, right: 164, bottom: 182, area: 14091 },
    reach: { left: 22, top: 20, right: 170, bottom: 182 },
  },
  mouse: {
    cell: 192,
    rest: { left: 20, top: 39, right: 171, bottom: 182, area: 10833 },
    reach: { left: 10, top: 25, right: 182, bottom: 182 },
  },
  parrot: {
    cell: 192,
    rest: { left: 33, top: 24, right: 159, bottom: 182, area: 10554 },
    reach: { left: 24, top: 17, right: 168, bottom: 182 },
  },
  goldfish: {
    cell: 192,
    rest: { left: 12, top: 15, right: 179, bottom: 182, area: 16378 },
    reach: { left: 10, top: 13, right: 182, bottom: 182 },
  },
};

/** Pets that swim or hover, drawn centred in the avatar instead of standing on its baseline. */
const FLOATING_BOT_PET_IDS: ReadonlyArray<BuiltInBotPetId> = ["goldfish"];

// The share of an avatar's side a resting body's size takes, as `botPetFit` measures size.
const BOT_PET_BODY_SHARE = 0.64;
// Where a standing pet's feet rest, as a share of the avatar's side from its top.
const BOT_PET_BASELINE = 0.94;

/**
 * A pet's drawn cell size and top-left corner in a square avatar, as fractions of its side. One
 * scale per pet, so states never resize it: resting bodies match across pets, shrunk where needed
 * to fit every base state. Pets stand centred on one baseline; a swimmer floats centred.
 */
export const botPetFit = (petId: BuiltInBotPetId | null) => {
  if (petId === null) return { cell: 1, left: 0, top: 0 };
  const { cell, rest, reach } = BUILT_IN_BOT_PET_BODIES[petId];
  const floats = FLOATING_BOT_PET_IDS.includes(petId);
  // Between the bounds, which overstate fins and ears, and the opaque area, which understates them.
  const restSize = Math.sqrt(
    Math.sqrt((rest.right - rest.left) * (rest.bottom - rest.top)) * Math.sqrt(rest.area),
  );
  const reachHeight = reach.bottom - reach.top;
  const scale = Math.min(
    BOT_PET_BODY_SHARE / restSize,
    1 / (reach.right - reach.left),
    (floats ? 1 : BOT_PET_BASELINE) / reachHeight,
  );
  return {
    cell: scale * cell,
    left: 0.5 - (scale * (reach.left + reach.right)) / 2,
    top: floats
      ? 0.5 - (scale * (reach.top + reach.bottom)) / 2
      : BOT_PET_BASELINE - scale * reach.bottom,
  };
};
export type BotPetFit = ReturnType<typeof botPetFit>;

/**
 * How a state's 4 frames loop. Most generated motions end away from where they start, so they
 * play forward and back (1 2 3 4 3 2) instead of popping from the last frame to the first; a
 * true cycle, like the hamster's wheel or any pet's walk, plays straight through.
 */
const BUILT_IN_BOT_PET_CYCLES: Readonly<Record<BuiltInBotPetId, ReadonlyArray<string>>> = {
  cat: ["walking"],
  dog: ["walking"],
  "guinea-pig": ["walking"],
  rabbit: ["walking"],
  hamster: ["working", "walking"],
  mouse: ["walking"],
  parrot: ["walking"],
  goldfish: ["working", "walking"],
};

export const botPetStateLoop = (petId: string, state: string): "cycle" | "pingpong" =>
  isBuiltInBotPetId(petId) && BUILT_IN_BOT_PET_CYCLES[petId].includes(state) ? "cycle" : "pingpong";

/** Milliseconds each frame shows while a pet moves. */
export const BOT_PET_FRAME_MS = 140;

/** Where the web bundle serves a built-in pet's sheet. The server reads the same path for references. */
export const builtInBotPetSheetPath = (petId: BuiltInBotPetId) => `/bots/pets/${petId}.png`;

export const BOT_PET_SPECIES = [...BUILT_IN_BOT_PET_IDS, "other"] as const;
export const BotPetSpecies = Schema.Literals(BOT_PET_SPECIES);
export type BotPetSpecies = typeof BotPetSpecies.Type;

export const BotPetId = Schema.String.check(Schema.isPattern(/^[a-z0-9][a-z0-9-]{0,63}$/u)).pipe(
  Schema.brand("BotPetId"),
);
export type BotPetId = typeof BotPetId.Type;

export const BotPetStateId = Schema.String.check(Schema.isPattern(/^[a-z][a-z0-9-]{0,31}$/u));
export type BotPetStateId = typeof BotPetStateId.Type;

export const isBuiltInBotPetId = (petId: string): petId is BuiltInBotPetId =>
  (BUILT_IN_BOT_PET_IDS as ReadonlyArray<string>).includes(petId);

/** What a learned motion feels like, so the pet can pick one that fits on its own. */
export const BOT_PET_MOODS = [
  "tired",
  "happy",
  "bored",
  "playful",
  "waiting",
  "celebrating",
] as const;
export const BotPetMood = Schema.Literals(BOT_PET_MOODS);
export type BotPetMood = typeof BotPetMood.Type;

/** A one-shot moment the user gives a pet, played on their own screen only. */
export type BotPetCare = "feed" | "pet";

/** Learned motions' moods by state id. A motion without an entry falls back to `botPetMotionMoods`. */
const BotPetMotionMoods = Schema.Record(BotPetStateId, Schema.Array(BotPetMood));
export type BotPetMoods = typeof BotPetMotionMoods.Type;

/** A pet the user made from a photo. `sheet` is the file name inside the pet's directory. */
export const CustomBotPet = Schema.Struct({
  id: BotPetId,
  label: TrimmedNonEmptyString.check(Schema.isMaxLength(40)),
  species: BotPetSpecies,
  sheet: TrimmedNonEmptyString,
  columns: Schema.Literal(BOT_PET_COLUMNS),
  states: Schema.Array(BotPetStateId),
  /**
   * Base states not drawn yet, while the pet is still being drawn or after a drawing failed. The
   * sheet shows them as the idle frames, or as a placeholder until idle is drawn.
   */
  missing: Schema.optionalKey(Schema.Array(BotPetStateId)),
  moods: Schema.optionalKey(BotPetMotionMoods),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
});
export type CustomBotPet = typeof CustomBotPet.Type;

/** Motions learned by a built-in pet. `sheet` holds only the learned rows, in `states` order. */
export const BotPetOverlay = Schema.Struct({
  petId: BotPetId,
  sheet: TrimmedNonEmptyString,
  columns: Schema.Literal(BOT_PET_COLUMNS),
  states: Schema.Array(BotPetStateId),
  moods: Schema.optionalKey(BotPetMotionMoods),
  updatedAt: IsoDateTime,
});
export type BotPetOverlay = typeof BotPetOverlay.Type;

export const BotPetListResult = Schema.Struct({
  builtIn: Schema.Array(BotPetId),
  custom: Schema.Array(CustomBotPet),
  overlays: Schema.Array(BotPetOverlay),
});
export type BotPetListResult = typeof BotPetListResult.Type;

export const BotPetJobStatus = Schema.Literals([
  "queued",
  "generating",
  "processing",
  "ready",
  "failed",
]);
export type BotPetJobStatus = typeof BotPetJobStatus.Type;

/** Why a job failed, for the client to explain in its own words. */
export const BotPetJobFailure = Schema.Literals([
  "image-generation-unavailable",
  "image-generation-failed",
  "invalid-art",
  "learned-state-limit",
  "pet-not-found",
  "storage",
  "interrupted",
]);
export type BotPetJobFailure = typeof BotPetJobFailure.Type;

/** Why Codex could not draw an image, read from its run, for the client to explain. */
export const BotPetDrawFailure = Schema.Literals([
  "timeout",
  "no-image",
  "usage-limit",
  "signed-out",
  "image-generation-off",
  "model-unsupported",
  "network",
  "codex-unavailable",
  "codex-error",
]);
export type BotPetDrawFailure = typeof BotPetDrawFailure.Type;

/** What draws a job: the provider instance, its model, and the reasoning effort the run asks for. */
export const BotPetDrawnWith = Schema.Struct({
  provider: TrimmedNonEmptyString,
  /** The model's display name. Absent when Codex picks its own default, which only it knows. */
  model: Schema.optionalKey(TrimmedNonEmptyString),
  reasoningEffort: Schema.optionalKey(TrimmedNonEmptyString),
});
export type BotPetDrawnWith = typeof BotPetDrawnWith.Type;

/** The most of a provider's error output a job keeps, trimmed and with secrets removed. */
export const BOT_PET_FAILURE_DETAIL_MAX_LENGTH = 1_000;

export const BotPetJob = Schema.Struct({
  id: TrimmedNonEmptyString,
  kind: Schema.Literals(["create-pet", "learn-motion"]),
  petId: BotPetId,
  /** The pet's name for a new pet; the motion for a learned one. */
  label: TrimmedNonEmptyString,
  stateId: Schema.optionalKey(BotPetStateId),
  /** The base states a new pet's job draws, in order. Absent: every base state. */
  states: Schema.optionalKey(Schema.Array(BotPetStateId)),
  status: BotPetJobStatus,
  /** Images generated so far out of `total`, a determinate progress. */
  progress: Schema.Struct({ done: NonNegativeInt, total: NonNegativeInt }),
  failure: Schema.optionalKey(BotPetJobFailure),
  /** Set on an `image-generation-failed` job whose image ran past `BOT_PET_IMAGE_TIMEOUT_MINUTES`. */
  timedOut: Schema.optionalKey(Schema.Boolean),
  /** Why an `image-generation-failed` job's drawing failed. */
  drawFailure: Schema.optionalKey(BotPetDrawFailure),
  /** The provider's own words for a failure, trimmed and without secrets. */
  failureDetail: Schema.optionalKey(Schema.String),
  /** Set once the job starts drawing. */
  drawnWith: Schema.optionalKey(BotPetDrawnWith),
  createdAt: IsoDateTime,
  /** When it stopped waiting in line and began drawing. */
  startedAt: Schema.optionalKey(IsoDateTime),
  /**
   * While generating, the image being drawn: when it began and which try this is, since malformed
   * art is drawn again. A new pet draws `BOT_PET_BASE_STATES` in order, one image each.
   */
  currentImage: Schema.optionalKey(Schema.Struct({ startedAt: IsoDateTime, attempt: PositiveInt })),
  updatedAt: IsoDateTime,
});
export type BotPetJob = typeof BotPetJob.Type;

/** How long Codex may spend on one image before the job fails. */
export const BOT_PET_IMAGE_TIMEOUT_MINUTES = 6;

/** Whether a machine can draw pets, or why it cannot. */
export const BotPetDrawingAvailability = Schema.Literals([
  "available",
  "no-codex",
  "signed-out",
  "image-generation-off",
]);
export type BotPetDrawingAvailability = typeof BotPetDrawingAvailability.Type;

export const isBotPetJobActive = (job: BotPetJob) =>
  job.status !== "ready" && job.status !== "failed";

/** A job finishing up is about to commit its files, so only waiting and drawing ones can stop. */
export const isBotPetJobCancellable = (job: BotPetJob) =>
  job.status === "queued" || job.status === "generating";

/** How long a finished job stays listed, so a failure or a new motion is still seen later. */
export const BOT_PET_FINISHED_JOB_LISTED_MS = 60 * 60 * 1000;

/**
 * The jobs a bot shows, newest first as the server keeps them: its pet's motions and every new
 * pet, while they run and for a while after they finish (at or after `finishedSince`, epoch ms).
 */
export const botPetJobsForPet = (
  jobs: ReadonlyArray<BotPetJob>,
  petId: string,
  finishedSince: number,
) =>
  jobs.filter(
    (job) =>
      (job.kind === "create-pet" || job.petId === petId) &&
      (isBotPetJobActive(job) || Date.parse(job.updatedAt) >= finishedSince),
  );

const BOT_PET_JOB_LEAD_ORDER: Readonly<Record<BotPetJobStatus, number>> = {
  generating: 0,
  processing: 0,
  queued: 1,
  failed: 2,
  ready: 3,
};

/** The job to show where there is room for one: drawing, then waiting, then failed, then done. */
export const leadBotPetJob = (jobs: ReadonlyArray<BotPetJob>): BotPetJob | undefined =>
  [...jobs].sort(
    (left, right) => BOT_PET_JOB_LEAD_ORDER[left.status] - BOT_PET_JOB_LEAD_ORDER[right.status],
  )[0];

const RETRYABLE_BOT_PET_JOB_FAILURES: ReadonlyArray<BotPetJobFailure> = [
  "image-generation-failed",
  "invalid-art",
  "storage",
  "interrupted",
];

/**
 * A failed motion can be asked for again from its label. A new pet that failed partway draws the
 * motions it is still missing; a server that kept no partial pet has nothing to retry.
 */
export const canRetryBotPetJob = (job: BotPetJob, list: Pick<BotPetListResult, "custom"> | null) =>
  job.status === "failed" &&
  job.failure !== undefined &&
  RETRYABLE_BOT_PET_JOB_FAILURES.includes(job.failure) &&
  (job.kind === "learn-motion" ||
    (list?.custom.find((pet) => pet.id === job.petId)?.missing?.length ?? 0) > 0);

export const BotPetCreateInput = Schema.Struct({
  /** A pending image upload from `attachments.createUploadUrl`. */
  photoAttachmentId: TrimmedNonEmptyString.check(Schema.isMaxLength(256)),
  name: TrimmedNonEmptyString.check(Schema.isMaxLength(40)),
  species: BotPetSpecies,
});
export type BotPetCreateInput = typeof BotPetCreateInput.Type;

export const BotPetLearnMotionInput = Schema.Struct({
  petId: BotPetId,
  motion: TrimmedNonEmptyString.check(Schema.isMaxLength(80)),
  /** Absent: read from the motion's words (`botPetMotionMoods`). */
  moods: Schema.optionalKey(Schema.Array(BotPetMood)),
});
export type BotPetLearnMotionInput = typeof BotPetLearnMotionInput.Type;

export const BotPetForgetMotionInput = Schema.Struct({
  petId: BotPetId,
  stateId: BotPetStateId,
});
export type BotPetForgetMotionInput = typeof BotPetForgetMotionInput.Type;

export const BotPetDeleteInput = Schema.Struct({ petId: BotPetId });
export type BotPetDeleteInput = typeof BotPetDeleteInput.Type;

export const BotPetDrawMissingInput = Schema.Struct({ petId: BotPetId });
export type BotPetDrawMissingInput = typeof BotPetDrawMissingInput.Type;

export const BotPetCancelJobInput = Schema.Struct({ jobId: TrimmedNonEmptyString });
export type BotPetCancelJobInput = typeof BotPetCancelJobInput.Type;

export class ImageGenerationUnavailableError extends Schema.TaggedError<ImageGenerationUnavailableError>()(
  "ImageGenerationUnavailableError",
  {},
) {
  override get message(): string {
    return "Custom pets need Codex with image generation turned on.";
  }
}

export class ImageGenerationFailedError extends Schema.TaggedError<ImageGenerationFailedError>()(
  "ImageGenerationFailedError",
  {
    stage: Schema.Literals(["spawn", "exit", "timeout", "no-image", "read"]),
    reason: Schema.optionalKey(BotPetDrawFailure),
    /** The provider's own words, trimmed and without secrets, safe to show and log. */
    detail: Schema.optionalKey(Schema.String),
    cause: Schema.optionalKey(Schema.Defect()),
  },
) {
  override get message(): string {
    return this.stage === "no-image"
      ? "Codex finished without generating an image."
      : this.stage === "timeout"
        ? "Codex took too long to generate the image."
        : "Codex could not generate the image.";
  }
}

export class BotPetNotFoundError extends Schema.TaggedError<BotPetNotFoundError>()(
  "BotPetNotFoundError",
  { petId: Schema.String },
) {
  override get message(): string {
    return "That pet was not found.";
  }
}

export class BotPetStateNotFoundError extends Schema.TaggedError<BotPetStateNotFoundError>()(
  "BotPetStateNotFoundError",
  { petId: Schema.String, stateId: Schema.String },
) {
  override get message(): string {
    return "That pet has not learned this motion.";
  }
}

export class BotPetLearnedStateLimitError extends Schema.TaggedError<BotPetLearnedStateLimitError>()(
  "BotPetLearnedStateLimitError",
  { petId: Schema.String, limit: Schema.Number },
) {
  override get message(): string {
    return `A pet can learn at most ${this.limit} motions.`;
  }
}

export class BotPetPhotoNotFoundError extends Schema.TaggedError<BotPetPhotoNotFoundError>()(
  "BotPetPhotoNotFoundError",
  {},
) {
  override get message(): string {
    return "The uploaded photo was not found. Upload it again.";
  }
}

export class BotPetStorageError extends Schema.TaggedError<BotPetStorageError>()(
  "BotPetStorageError",
  {
    operation: Schema.Literals(["read", "write", "delete"]),
    cause: Schema.Defect(),
  },
) {
  override get message(): string {
    return "Failed to update the pet files.";
  }
}

export class BotPetJobNotFoundError extends Schema.TaggedError<BotPetJobNotFoundError>()(
  "BotPetJobNotFoundError",
  {},
) {
  override get message(): string {
    return "No queued or drawing pet job matches.";
  }
}

export class BotPetInUseError extends Schema.TaggedError<BotPetInUseError>()("BotPetInUseError", {
  petId: Schema.String,
  botNames: Schema.Array(Schema.String),
}) {
  override get message(): string {
    return `${this.botNames.join(", ")} still use this pet. Give them another pet first.`;
  }
}

export const BotPetError = Schema.Union([
  ImageGenerationUnavailableError,
  BotPetInUseError,
  BotPetNotFoundError,
  BotPetStateNotFoundError,
  BotPetLearnedStateLimitError,
  BotPetPhotoNotFoundError,
  BotPetStorageError,
  BotPetJobNotFoundError,
]);
export type BotPetError = typeof BotPetError.Type;

export const BOT_PET_WS_METHODS = {
  list: "botPets.list",
  create: "botPets.create",
  learnMotion: "botPets.learnMotion",
  forgetMotion: "botPets.forgetMotion",
  delete: "botPets.delete",
  cancelJob: "botPets.cancelJob",
  drawMissing: "botPets.drawMissing",
  subscribeJobs: "botPets.subscribeJobs",
  drawingAvailability: "botPets.drawingAvailability",
} as const;

const RpcError = Schema.Union([BotPetError, EnvironmentAuthorizationError]);

export const BotPetRpcs = [
  Rpc.make(BOT_PET_WS_METHODS.list, {
    payload: Schema.Struct({}),
    success: BotPetListResult,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.create, {
    payload: BotPetCreateInput,
    success: BotPetJob,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.learnMotion, {
    payload: BotPetLearnMotionInput,
    success: BotPetJob,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.forgetMotion, {
    payload: BotPetForgetMotionInput,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.delete, {
    payload: BotPetDeleteInput,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.cancelJob, {
    payload: BotPetCancelJobInput,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.drawMissing, {
    payload: BotPetDrawMissingInput,
    success: BotPetJob,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.drawingAvailability, {
    payload: Schema.Struct({}),
    success: BotPetDrawingAvailability,
    error: RpcError,
  }),
  Rpc.make(BOT_PET_WS_METHODS.subscribeJobs, {
    payload: Schema.Struct({}),
    success: Schema.Array(BotPetJob),
    error: EnvironmentAuthorizationError,
    stream: true,
  }),
] as const;

/** Where a state's first frame sits on a sheet that holds `states` in order. */
export const botPetStateCell = (stateIndex: number) => ({
  row: Math.floor(stateIndex / 2),
  column: (stateIndex % 2) * BOT_PET_FRAMES_PER_STATE,
});

export type BotPetSheetSource = "base" | "overlay";

/**
 * Finds a state's frames on a pet whose learned states may live on an overlay sheet. A custom pet
 * has every state on its own sheet; a built-in pet keeps the base states on the bundled sheet.
 */
export const locateBotPetState = (
  pet: { readonly states: ReadonlyArray<string> },
  overlay: { readonly states: ReadonlyArray<string> } | undefined,
  stateId: string,
): { readonly sheet: BotPetSheetSource; readonly row: number; readonly column: number } | null => {
  const baseIndex = pet.states.indexOf(stateId);
  if (baseIndex >= 0) return { sheet: "base", ...botPetStateCell(baseIndex) };
  const overlayIndex = overlay?.states.indexOf(stateId) ?? -1;
  if (overlayIndex >= 0) return { sheet: "overlay", ...botPetStateCell(overlayIndex) };
  const fallback = BOT_PET_STATE_FALLBACKS[stateId];
  return fallback === undefined ? null : locateBotPetState(pet, overlay, fallback);
};

/**
 * Every state a pet can play: a custom pet's own list, or a built-in pet's base states followed
 * by its learned ones. Null for a pet that is neither built in nor in `list`.
 */
export const botPetStates = (
  list: Pick<BotPetListResult, "custom" | "overlays">,
  petId: string,
): ReadonlyArray<string> | null => {
  const custom = list.custom.find((pet) => pet.id === petId);
  if (custom !== undefined) return custom.states;
  if (!isBuiltInBotPetId(petId)) return null;
  const overlay = list.overlays.find((entry) => entry.petId === petId);
  return [...BOT_PET_BASE_STATES, ...(overlay?.states ?? [])];
};

/** A learned state's id from its description, unique among `taken`. */
export const botPetStateIdFromMotion = (motion: string, taken: ReadonlyArray<string>): string => {
  const slug =
    motion
      .toLowerCase()
      .normalize("NFKD")
      .replace(/[^a-z0-9]+/gu, "-")
      .replace(/^-+|-+$/gu, "")
      .replace(/^[^a-z]+/u, "")
      .slice(0, 24)
      .replace(/-+$/u, "") || "motion";
  if (!taken.includes(slug)) return slug;
  for (let suffix = 2; ; suffix += 1) {
    const candidate = `${slug}-${suffix}`;
    if (!taken.includes(candidate)) return candidate;
  }
};

/**
 * A learned motion's name to show. Only its state id is kept once the job is gone, so this reads
 * the words back out of the slug `botPetStateIdFromMotion` made.
 */
export const botPetMotionLabel = (stateId: string) => stateId.replaceAll("-", " ");

// Read from a motion's own words when nobody said how it feels. First match wins.
const BOT_PET_MOOD_KEYWORDS: ReadonlyArray<readonly [BotPetMood, ReadonlyArray<string>]> = [
  ["tired", ["stretch", "yawn", "nap"]],
  ["bored", ["eat", "groom", "lick"]],
  ["playful", ["zoomies", "pounce", "chase"]],
  ["celebrating", ["dance", "jump", "spin"]],
  ["waiting", ["tap", "pace", "peek"]],
  ["happy", ["purr", "wag"]],
];

/** A learned motion's moods: the ones stored when it was learned, else read from its words. */
export const botPetMotionMoods = (
  stateId: string,
  stored?: Readonly<Record<string, ReadonlyArray<BotPetMood>>>,
): ReadonlyArray<BotPetMood> => {
  const own = stored?.[stateId];
  if (own !== undefined && own.length > 0) return own;
  const found = BOT_PET_MOOD_KEYWORDS.find(([, words]) =>
    words.some((word) => stateId.includes(word)),
  );
  return [found?.[0] ?? "playful"];
};
