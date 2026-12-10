import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

import {
  BotId,
  BotMemoryNoteId,
  ForwardCompatibleArray,
  IsoDateTime,
  NonNegativeInt,
  PositiveInt,
  ProjectId,
  RunId,
  ScheduledTaskId,
  ThreadId,
  TrimmedNonEmptyString,
} from "./baseSchemas.ts";
import { BotPetId, BotPetStateId } from "./botPets.ts";
import { ModelSelection } from "./modelSelection.ts";

export const BOT_NAME_MAX_LENGTH = 48;
export const BOT_INSTRUCTIONS_MAX_LENGTH = 8_000;
export const BOT_ANTI_JOBS_MAX_LENGTH = 4_000;
export const BOT_MEMORY_NOTE_MAX_LENGTH = 500;
export const BOT_MEMORY_MAX_NOTES = 100;
export const BOT_DAILY_RUN_CAP_MAX = 1_000;
/** Recent unattended runs a bot summary carries, enough for an unread count and hiding quiet runs. */
export const BOT_RECENT_RUNS_LIMIT = 100;
export const BOT_WATCH_GOAL_MAX_LENGTH = 2_000;
/** Goal follow-ups one watched session gets in a day before the bot stops and tells the user. */
export const BOT_WATCH_DAILY_FOLLOW_UP_LIMIT = 40;

export const BotName = TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_NAME_MAX_LENGTH));
export const BotInstructions = Schema.String.check(Schema.isMaxLength(BOT_INSTRUCTIONS_MAX_LENGTH));
export const BotAntiJobs = Schema.String.check(Schema.isMaxLength(BOT_ANTI_JOBS_MAX_LENGTH));
/** What the bot follows a watched session up toward each time it stops. */
export const BotWatchGoal = Schema.String.check(Schema.isMaxLength(BOT_WATCH_GOAL_MAX_LENGTH));
export const BotDailyRunCap = Schema.Int.check(
  Schema.isGreaterThanOrEqualTo(1),
  Schema.isLessThanOrEqualTo(BOT_DAILY_RUN_CAP_MAX),
);

/** What woke a bot when nobody was in its thread. */
export const BotRunTrigger = Schema.Literals([
  "routine",
  "webhook",
  "bot_message",
  "session",
  "pr",
  /** A delegated task finished for a run nobody was watching. */
  "task",
]);
export type BotRunTrigger = typeof BotRunTrigger.Type;

export const BotRunOutcome = Schema.Literals([
  "running",
  "replied",
  /** Done for another bot, whose thread got the reply. */
  "answered",
  /** Not a run: something the bot did to a session, such as starting or stopping it. */
  "acted",
  "stayed_quiet",
  "failed",
  "skipped",
]);
export type BotRunOutcome = typeof BotRunOutcome.Type;

/**
 * An unattended run that left a run in the thread, newest first. `at` is when it finished, or
 * when it started while it is still running.
 */
export const BotRecentRun = Schema.Struct({
  runId: RunId,
  /** Absent from servers older than this field. */
  trigger: Schema.optional(BotRunTrigger),
  outcome: Schema.Literals(["running", "replied", "answered", "stayed_quiet", "failed"]),
  at: IsoDateTime,
});
export type BotRecentRun = typeof BotRecentRun.Type;

/** A thread the bot started, which it can keep managing. */
export const BotSession = Schema.Struct({
  threadId: ThreadId,
  projectId: ProjectId,
  title: Schema.String,
  startedAt: IsoDateTime,
  /** Whether the bot is woken when it finishes, fails or needs input. */
  watching: Schema.Boolean,
  /** False for a thread someone else started that the bot only watches. */
  startedByBot: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(true))),
  /** Each time it stops, the bot checks it against this and follows up until it is met. */
  goal: Schema.NullOr(BotWatchGoal).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
  /** Goal follow-ups in the last day, up to `BOT_WATCH_DAILY_FOLLOW_UP_LIMIT`. */
  followUpsToday: NonNegativeInt.pipe(Schema.withDecodingDefault(Effect.succeed(0))),
});
export type BotSession = typeof BotSession.Type;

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
  /**
   * Its unattended runs continue its whole conversation. Off: each starts a fresh session from
   * its memory and recent messages, so its cost does not grow with the bot's age.
   */
  rememberWholeConversation: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(false))),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
  recentRuns: ForwardCompatibleArray(BotRecentRun),
  /** Threads the bot started in this environment, newest first. Absent from older servers. */
  sessions: Schema.optional(ForwardCompatibleArray(BotSession)),
  /** The chat its last clear replaced; a client still showing it moves to `threadId`. */
  formerThreadId: Schema.optional(ThreadId),
});
export type Bot = typeof Bot.Type;

/** A bot playing one of its pet's states for a moment, after `bot_react`. Never persisted. */
export const BotReaction = Schema.Struct({ botId: BotId, stateId: BotPetStateId });
export type BotReaction = typeof BotReaction.Type;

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
  rememberWholeConversation: Schema.optional(Schema.Boolean),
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

export const BotClearChatInput = Schema.Struct({ botId: BotId });
export type BotClearChatInput = typeof BotClearChatInput.Type;

/** Stops waking the bot for one of its sessions; the bot can watch it again. */
export const BotStopWatchingInput = Schema.Struct({ botId: BotId, threadId: ThreadId });
export type BotStopWatchingInput = typeof BotStopWatchingInput.Type;

/** Starts or stops waking the bot for any thread here. `goal` omitted keeps it; null or "" clears. */
export const BotWatchThreadInput = Schema.Struct({
  botId: BotId,
  threadId: ThreadId,
  watching: Schema.Boolean,
  goal: Schema.optional(Schema.NullOr(BotWatchGoal)),
});
export type BotWatchThreadInput = typeof BotWatchThreadInput.Type;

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
  /**
   * The same skip repeated with nothing run between: how many, from `startedAt` to `finishedAt`.
   * Absent for a single entry.
   */
  skipCount: Schema.optional(PositiveInt),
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

const BOT_MESSAGE_HEADER = /^(?:Request|Answer) from the bot [^\n]*\n\n/u;

/**
 * A bot-to-bot message as the receiving agent reads it. A request's reply goes back to the
 * asker as an answer; an answer asks for nothing, so two bots never thank each other forever.
 */
export const formatBotMessage = (kind: "request" | "answer", fromName: string, text: string) =>
  kind === "request"
    ? `Request from the bot ${fromName}. Do it in this thread; your last reply in this run is sent back to ${fromName} as the answer.\n\n${text}`
    : `Answer from the bot ${fromName} to your request. It needs no reply or acknowledgement.\n\n${text}`;

/** The text of a message made by `formatBotMessage`, without its header. */
export const botMessageBody = (message: string) => message.replace(BOT_MESSAGE_HEADER, "");

/** Message ids of the prompts that wake a bot when a session it watches changes. */
export const BOT_SESSION_WAKE_MESSAGE_ID_PREFIX = "bot-session:";
/** The message id of a bot maker's opening brief, which clients hide: the model reads it. */
export const BOT_MAKER_MESSAGE_ID_PREFIX = "bot-maker:";

export class BotError extends Schema.TaggedError<BotError>()("BotError", {
  message: Schema.String,
  botId: Schema.optional(BotId),
  cause: Schema.optional(Schema.Defect()),
}) {}
