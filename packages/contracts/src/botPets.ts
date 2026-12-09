import * as Schema from "effect/Schema";
import * as Rpc from "effect/rpc/Rpc";

import { EnvironmentAuthorizationError } from "./auth.ts";
import { IsoDateTime, NonNegativeInt, TrimmedNonEmptyString } from "./baseSchemas.ts";

/**
 * A pet sheet is one PNG: 8 columns of square cells, each state 4 consecutive frames, two states
 * per row. State `i` sits in row `floor(i / 2)`, columns `(i % 2) * 4` to `+ 3`.
 */
export const BOT_PET_COLUMNS = 8;
export const BOT_PET_FRAMES_PER_STATE = 4;
// Twice the largest pet drawn on screen (40px), so sheets stay sharp on 2x displays and small.
export const BOT_PET_CELL_SIZE = 80;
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
] as const;
export type BotPetBaseState = (typeof BOT_PET_BASE_STATES)[number];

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

/** A pet's resting body in its sheet: the idle frames' opaque bounds and mean opaque area, in cell pixels. */
export interface BotPetBody {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly area: number;
}

/**
 * The bundled sheets' resting bodies. The sheet pipeline fits every frame of a pet into its cell,
 * so how much of the cell the resting body fills, and where, differs per pet. Checked against the
 * sheets in `PetSheet.test.ts`.
 */
export const BUILT_IN_BOT_PET_BODIES: Readonly<Record<BuiltInBotPetId, BotPetBody>> = {
  cat: { left: 24, top: 20, right: 58, bottom: 76, area: 1311 },
  dog: { left: 25, top: 27, right: 68, bottom: 76, area: 1246 },
  "guinea-pig": { left: 8, top: 21, right: 71, bottom: 76, area: 2610 },
  rabbit: { left: 24, top: 22, right: 66, bottom: 76, area: 1804 },
  hamster: { left: 19, top: 18, right: 67, bottom: 76, area: 2154 },
  mouse: { left: 19, top: 26, right: 65, bottom: 76, area: 1346 },
  parrot: { left: 22, top: 14, right: 69, bottom: 76, area: 1851 },
  goldfish: { left: 12, top: 11, right: 74, bottom: 76, area: 2197 },
};

// The share of an avatar's side a resting body's size takes, as `botPetFit` measures size.
const BOT_PET_BODY_SHARE = 0.64;

/**
 * How to draw a pet so its resting body is centred in the avatar box at a consistent size, as
 * fractions of the box: scale about the centre, then translate. `width` is the body's drawn width.
 * Other states may draw past the box; that is expected, nothing clips them.
 */
export const botPetFit = (body: BotPetBody | null) => {
  if (body === null) return { scale: 1, x: 0, y: 0, width: 1 };
  const width = body.right - body.left;
  const height = body.bottom - body.top;
  // Between the bounds, which overstate fins and ears, and the opaque area, which understates them.
  const size = Math.sqrt(Math.sqrt(width * height) * Math.sqrt(body.area));
  const scale = (BOT_PET_BODY_SHARE * BOT_PET_CELL_SIZE) / size;
  const half = BOT_PET_CELL_SIZE / 2;
  return {
    scale,
    x: (scale * (half - (body.left + body.right) / 2)) / BOT_PET_CELL_SIZE,
    y: (scale * (half - (body.top + body.bottom) / 2)) / BOT_PET_CELL_SIZE,
    width: (scale * width) / BOT_PET_CELL_SIZE,
  };
};
export type BotPetFit = ReturnType<typeof botPetFit>;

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

/** A pet the user made from a photo. `sheet` is the file name inside the pet's directory. */
export const CustomBotPet = Schema.Struct({
  id: BotPetId,
  label: TrimmedNonEmptyString.check(Schema.isMaxLength(40)),
  species: BotPetSpecies,
  sheet: TrimmedNonEmptyString,
  columns: Schema.Literal(BOT_PET_COLUMNS),
  states: Schema.Array(BotPetStateId),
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

export const BotPetJob = Schema.Struct({
  id: TrimmedNonEmptyString,
  kind: Schema.Literals(["create-pet", "learn-motion"]),
  petId: BotPetId,
  /** The pet's name for a new pet; the motion for a learned one. */
  label: TrimmedNonEmptyString,
  stateId: Schema.optionalKey(BotPetStateId),
  status: BotPetJobStatus,
  /** Images generated so far out of `total`, a determinate progress. */
  progress: Schema.Struct({ done: NonNegativeInt, total: NonNegativeInt }),
  failure: Schema.optionalKey(BotPetJobFailure),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
});
export type BotPetJob = typeof BotPetJob.Type;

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
});
export type BotPetLearnMotionInput = typeof BotPetLearnMotionInput.Type;

export const BotPetForgetMotionInput = Schema.Struct({
  petId: BotPetId,
  stateId: BotPetStateId,
});
export type BotPetForgetMotionInput = typeof BotPetForgetMotionInput.Type;

export const BotPetDeleteInput = Schema.Struct({ petId: BotPetId });
export type BotPetDeleteInput = typeof BotPetDeleteInput.Type;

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
]);
export type BotPetError = typeof BotPetError.Type;

export const BOT_PET_WS_METHODS = {
  list: "botPets.list",
  create: "botPets.create",
  learnMotion: "botPets.learnMotion",
  forgetMotion: "botPets.forgetMotion",
  delete: "botPets.delete",
  subscribeJobs: "botPets.subscribeJobs",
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
  return overlayIndex >= 0 ? { sheet: "overlay", ...botPetStateCell(overlayIndex) } : null;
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
