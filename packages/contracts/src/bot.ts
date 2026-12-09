import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

import {
  BotId,
  BotMemoryNoteId,
  ForwardCompatibleArray,
  IsoDateTime,
  NonNegativeInt,
  ProjectId,
  RunId,
  ScheduledTaskId,
  ThreadId,
  TrimmedNonEmptyString,
} from "./baseSchemas.ts";
import { ModelSelection } from "./modelSelection.ts";

export const BOT_NAME_MAX_LENGTH = 48;
export const BOT_INSTRUCTIONS_MAX_LENGTH = 8_000;
export const BOT_ANTI_JOBS_MAX_LENGTH = 4_000;
export const BOT_MEMORY_NOTE_MAX_LENGTH = 500;
export const BOT_MEMORY_MAX_NOTES = 100;
export const BOT_DAILY_RUN_CAP_MAX = 1_000;
/** Recent unattended runs a bot summary carries, enough for an unread count and hiding quiet runs. */
export const BOT_RECENT_RUNS_LIMIT = 100;

/** Built-in pet species. Clients map each to its sprite sheet; custom pets use their own ids. */
export const BOT_PET_SPECIES = [
  "cat",
  "dog",
  "guinea-pig",
  "rabbit",
  "hamster",
  "mouse",
  "parrot",
  "goldfish",
] as const;
export type BotPetSpecies = (typeof BOT_PET_SPECIES)[number];

export const BotName = TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_NAME_MAX_LENGTH));
/** A built-in species id such as `cat`, or a custom pet's id. */
export const BotPetId = TrimmedNonEmptyString.check(
  Schema.isMaxLength(64),
  Schema.isPattern(/^[a-z0-9][a-z0-9-]*$/),
);
export type BotPetId = typeof BotPetId.Type;
export const BotInstructions = Schema.String.check(Schema.isMaxLength(BOT_INSTRUCTIONS_MAX_LENGTH));
export const BotAntiJobs = Schema.String.check(Schema.isMaxLength(BOT_ANTI_JOBS_MAX_LENGTH));
export const BotDailyRunCap = Schema.Int.check(
  Schema.isGreaterThanOrEqualTo(1),
  Schema.isLessThanOrEqualTo(BOT_DAILY_RUN_CAP_MAX),
);

/** What woke a bot when nobody was in its thread. `ui`: the user used the bot's own page. */
export const BotRunTrigger = Schema.Literals(["routine", "webhook", "bot_message", "ui"]);
export type BotRunTrigger = typeof BotRunTrigger.Type;

export const BotRunOutcome = Schema.Literals([
  "running",
  "replied",
  "stayed_quiet",
  "failed",
  "skipped",
]);
export type BotRunOutcome = typeof BotRunOutcome.Type;

/**
 * An unattended run that left a run in the thread, newest first. `at` is when it finished, or
 * when it started while it runs.
 */
export const BotRecentRun = Schema.Struct({
  runId: RunId,
  outcome: Schema.Literals(["running", "replied", "stayed_quiet", "failed"]),
  at: IsoDateTime,
});
export type BotRecentRun = typeof BotRecentRun.Type;

export const Bot = Schema.Struct({
  id: BotId,
  name: BotName,
  pet: BotPetId,
  instructions: BotInstructions,
  antiJobs: BotAntiJobs,
  threadId: ThreadId,
  projectId: ProjectId,
  /** The bot's own folder on its server; artifacts and memory live in it. */
  folder: TrimmedNonEmptyString,
  modelSelection: ModelSelection,
  /** A cheaper model for runs nobody watches. Null: the thread's model. */
  routineModelSelection: Schema.NullOr(ModelSelection),
  /** Unattended runs allowed per local day. Null: no cap. */
  dailyRunCap: Schema.NullOr(BotDailyRunCap),
  paused: Schema.Boolean,
  /** No notifications for its messages; requests that need the user still notify. */
  muted: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(false))),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
  recentRuns: ForwardCompatibleArray(BotRecentRun),
});
export type Bot = typeof Bot.Type;

export const BotListResult = Schema.Struct({
  bots: ForwardCompatibleArray(Bot),
});
export type BotListResult = typeof BotListResult.Type;

export const BotSubscribeInput = Schema.Struct({});
export type BotSubscribeInput = typeof BotSubscribeInput.Type;

export const BotCreateInput = Schema.Struct({
  name: BotName,
  pet: BotPetId,
  instructions: BotInstructions,
  antiJobs: BotAntiJobs,
  modelSelection: ModelSelection,
  routineModelSelection: Schema.optional(Schema.NullOr(ModelSelection)),
  dailyRunCap: Schema.optional(Schema.NullOr(BotDailyRunCap)),
});
export type BotCreateInput = typeof BotCreateInput.Type;

export const BotUpdateInput = Schema.Struct({
  botId: BotId,
  name: Schema.optional(BotName),
  pet: Schema.optional(BotPetId),
  instructions: Schema.optional(BotInstructions),
  antiJobs: Schema.optional(BotAntiJobs),
  routineModelSelection: Schema.optional(Schema.NullOr(ModelSelection)),
  dailyRunCap: Schema.optional(Schema.NullOr(BotDailyRunCap)),
  muted: Schema.optional(Schema.Boolean),
});
export type BotUpdateInput = typeof BotUpdateInput.Type;

export const BotSetPausedInput = Schema.Struct({
  botId: BotId,
  paused: Schema.Boolean,
});
export type BotSetPausedInput = typeof BotSetPausedInput.Type;

export const BotMutationResult = Schema.Struct({ bot: Bot });
export type BotMutationResult = typeof BotMutationResult.Type;

export const BotDeleteInput = Schema.Struct({
  botId: BotId,
  /** Also remove the bot's folder: its artifacts and memory. */
  deleteFiles: Schema.Boolean,
});
export type BotDeleteInput = typeof BotDeleteInput.Type;

export const BotDeleteResult = Schema.Struct({ botId: BotId });
export type BotDeleteResult = typeof BotDeleteResult.Type;

export const BotMemoryNote = Schema.Struct({
  id: BotMemoryNoteId,
  text: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_MEMORY_NOTE_MAX_LENGTH)),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
});
export type BotMemoryNote = typeof BotMemoryNote.Type;

export const BotMemoryListInput = Schema.Struct({ botId: BotId });
export type BotMemoryListInput = typeof BotMemoryListInput.Type;

export const BotMemoryListResult = Schema.Struct({
  notes: Schema.Array(BotMemoryNote),
});
export type BotMemoryListResult = typeof BotMemoryListResult.Type;

/** Text is checked against the note cap in the service, so the agent gets a clear refusal. */
export const BotMemoryAddInput = Schema.Struct({
  botId: BotId,
  text: TrimmedNonEmptyString,
});
export type BotMemoryAddInput = typeof BotMemoryAddInput.Type;

export const BotMemoryUpdateInput = Schema.Struct({
  botId: BotId,
  noteId: BotMemoryNoteId,
  text: TrimmedNonEmptyString,
});
export type BotMemoryUpdateInput = typeof BotMemoryUpdateInput.Type;

export const BotMemoryDeleteInput = Schema.Struct({
  botId: BotId,
  noteId: BotMemoryNoteId,
});
export type BotMemoryDeleteInput = typeof BotMemoryDeleteInput.Type;

export const BotMemoryNoteResult = Schema.Struct({ note: BotMemoryNote });
export type BotMemoryNoteResult = typeof BotMemoryNoteResult.Type;

export const BotArtifactEntry = Schema.Struct({
  /** Relative to the artifacts folder, with `/` separators. */
  path: TrimmedNonEmptyString,
  absolutePath: TrimmedNonEmptyString,
  kind: Schema.Literals(["file", "directory"]),
  sizeBytes: NonNegativeInt,
  modifiedAt: Schema.NullOr(IsoDateTime),
});
export type BotArtifactEntry = typeof BotArtifactEntry.Type;

export const BotArtifactsListInput = Schema.Struct({ botId: BotId });
export type BotArtifactsListInput = typeof BotArtifactsListInput.Type;

export const BotArtifactsListResult = Schema.Struct({
  root: TrimmedNonEmptyString,
  entries: Schema.Array(BotArtifactEntry),
  /** More entries exist than the list carries. */
  truncated: Schema.Boolean,
});
export type BotArtifactsListResult = typeof BotArtifactsListResult.Type;

export const BotActivityEntry = Schema.Struct({
  id: TrimmedNonEmptyString,
  trigger: BotRunTrigger,
  outcome: BotRunOutcome,
  startedAt: IsoDateTime,
  finishedAt: Schema.NullOr(IsoDateTime),
  reason: Schema.NullOr(Schema.String),
  runId: Schema.NullOr(RunId),
  scheduledTaskId: Schema.NullOr(ScheduledTaskId),
  fromBotId: Schema.NullOr(BotId),
});
export type BotActivityEntry = typeof BotActivityEntry.Type;

export const BotActivityListInput = Schema.Struct({
  botId: BotId,
  limit: Schema.optional(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 500 }))),
});
export type BotActivityListInput = typeof BotActivityListInput.Type;

export const BotActivityListResult = Schema.Struct({
  entries: Schema.Array(BotActivityEntry),
});
export type BotActivityListResult = typeof BotActivityListResult.Type;

/** Starts a thread whose agent asks a few questions and then makes the bot. */
export const BotStartMakerInput = Schema.Struct({
  modelSelection: ModelSelection,
});
export type BotStartMakerInput = typeof BotStartMakerInput.Type;

export const BotStartMakerResult = Schema.Struct({ threadId: ThreadId });
export type BotStartMakerResult = typeof BotStartMakerResult.Type;

const BOT_UI_ACTION_MAX_LENGTH = 100;
/** The serialized `data` of one UI action. */
export const BOT_UI_ACTION_DATA_MAX_CHARS = 4_000;
/** Message ids of UI action prompts, which clients hide like routine prompts. */
export const BOT_UI_ACTION_MESSAGE_ID_PREFIX = "bot-ui:";

/** A press in the bot's own page (`ui/index.html`), delivered to the bot as an unattended run. */
export const BotUiActionInput = Schema.Struct({
  botId: BotId,
  action: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_UI_ACTION_MAX_LENGTH)),
  data: Schema.optional(Schema.Json),
});
export type BotUiActionInput = typeof BotUiActionInput.Type;

export const BotUiActionResult = Schema.Struct({});
export type BotUiActionResult = typeof BotUiActionResult.Type;

/** Deletes the bot's `ui` folder. */
export const BotRemoveUiInput = Schema.Struct({ botId: BotId });
export type BotRemoveUiInput = typeof BotRemoveUiInput.Type;

export const BotRemoveUiResult = Schema.Struct({});
export type BotRemoveUiResult = typeof BotRemoveUiResult.Type;

export class BotError extends Schema.TaggedError<BotError>()("BotError", {
  message: Schema.String,
  botId: Schema.optional(BotId),
  cause: Schema.optional(Schema.Defect()),
}) {}
