import {
  type ProjectId,
  type BotId,
  type EnvironmentId,
  BotMemoryNoteId,
  type MessageId,
  RunId,
  type ScheduledTaskId,
  type ThreadId,
} from "@t3tools/contracts/baseSchemas";
import {
  Bot,
  BotRecentRun as BotRecentRunSchema,
  BotSession,
  BOT_MEMORY_MAX_NOTES,
  BOT_MEMORY_NOTE_MAX_LENGTH,
  BOT_HIDDEN_RUNS_LIMIT,
  BOT_RECENT_RUNS_LIMIT,
  type BotHiddenRunsResult,
  BotLastReply,
  BotNotice,
  BotQuietHours,
  BotReplyChoices,
  BotRunFailure,
  BOT_REPLY_CHOICES_MAX,
  BOT_REPLY_CHOICE_MAX_LENGTH,
  type BotWatchAll,
  BOT_WATCH_DAILY_FOLLOW_UP_LIMIT,
  BotActivityEntry,
  BotError,
  BotMemoryNote,
  type BotMessageReaction,
  BotOkCard,
  BotOkRoutine,
  BotMorningBrief,
  type BotRunOutcome,
  BotVoice,
  BotRunNotice,
  BotRunTrigger,
  type BotSkill,
  BotSkillName,
} from "@t3tools/contracts/bot";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import { writeFileStringAtomically } from "@t3tools/shared/atomicWrite";
import * as NodeSqliteClient from "@t3tools/shared/nodeSqliteClient";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as PubSub from "effect/PubSub";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as SqlClient from "effect/sql/SqlClient";
import type * as SqlError from "effect/sql/SqlError";

import * as ServerConfig from "../config.ts";
import { makeThreadNotesStore, type ThreadNotesStore } from "./botThreadNotesStore.ts";
import { type SourceUpdate, UPDATE_REPLY_WINDOW_MS } from "./botEngagement.ts";
import { isThanksEmoji } from "./botMessageReactions.ts";
import { botSkillDescription } from "./botSkills.ts";
import { type BotFollowUps, type BotWatchEndReason, followUpsInWindow } from "./sessionWatch.ts";

/**
 * Bot records, their memory file and their activity log. Data only: the runtime policy reads it
 * beneath thread management, so nothing here may depend on orchestration services.
 */

interface BotRow {
  readonly bot_id: string;
  readonly name: string;
  readonly pet: string;
  readonly instructions: string;
  readonly anti_jobs: string;
  readonly thread_id: string;
  readonly project_id: string;
  readonly model_selection_json: string;
  readonly routine_model_selection_json: string | null;
  readonly daily_run_cap: number | null;
  readonly paused: number;
  readonly muted: number;
  readonly remember_whole_conversation: number;
  readonly watch_all: string;
  readonly former_thread_id: string | null;
  readonly voice_json: string | null;
  readonly morning_brief_json: string | null;
  readonly morning_brief_last_at: string | null;
  readonly screen_watch_since: string | null;
  readonly quiet_hours_json: string | null;
  readonly notice_json: string | null;
  readonly reply_choices_json: string | null;
  readonly reasoning_limit: string;
  readonly created_at: string;
  readonly updated_at: string;
}

interface ActivityRow {
  readonly activity_id: string;
  readonly bot_id: string;
  readonly trigger: string;
  readonly outcome: string;
  readonly started_at: string;
  readonly finished_at: string | null;
  readonly reason: string | null;
  readonly run_id: string | null;
  readonly scheduled_task_id: string | null;
  readonly from_bot_id: string | null;
  readonly answer_to_bot_id: string | null;
  readonly tag_thread_id: string | null;
  readonly skip_count: number | null;
  readonly from_remote_bot: string | null;
  readonly from_remote_machine: string | null;
}

interface RecentRunRow {
  readonly run_id: string;
  readonly trigger: string;
  readonly outcome: string;
  readonly at: string;
  readonly notice_json: string | null;
  readonly answer_to_bot_id: string | null;
  readonly about: string | null;
  readonly failure_json: string | null;
  readonly retried: number | null;
}

/** A failed run taken to be run again, with what the new run copies from it. */
export interface RetryClaim {
  readonly activityId: string;
  readonly runId: RunId;
  readonly trigger: BotRunTrigger;
  readonly scheduledTaskId: ScheduledTaskId | null;
  readonly about: string | null;
  readonly source: string | null;
  readonly fromBotId: BotId | null;
  readonly answerToBotId: BotId | null;
  readonly startedAt: string;
}

interface SessionRow {
  readonly bot_id: string;
  readonly thread_id: string;
  readonly project_id: string;
  readonly title: string;
  readonly started_at: string;
  readonly watching: number;
  readonly last_wake_key: string | null;
  readonly goal: string | null;
  readonly follow_ups: number;
  readonly follow_ups_since_ms: number | null;
  readonly started_by_bot: number;
  readonly environment_id: string | null;
  readonly machine: string | null;
  readonly ended_reason: string | null;
  readonly touched_at: string | null;
}

export interface BotIndexEntry {
  readonly botId: BotId;
  readonly threadId: ThreadId;
  readonly projectId: ProjectId;
  readonly watchAll: BotWatchAll;
  readonly paused: boolean;
}

/** A thread a bot watches, with the transitions it was last woken for. */
export interface BotWatch {
  readonly botId: BotId;
  readonly threadId: ThreadId;
  readonly title: string;
  /** When the watch began or the bot last acted on or read the thread; idleness counts from it. */
  readonly touchedAtMs: number;
  readonly recentWakeKeys: ReadonlyArray<string>;
  readonly goal: string | null;
  readonly followUps: BotFollowUps;
  /** Set for a session on a linked machine. */
  readonly remote: { readonly environmentId: EnvironmentId; readonly machine: string } | null;
}

/** A watch the server ended on its own, which comes back if what ended it is undone. */
export interface EndedWatch {
  readonly botId: BotId;
  readonly threadId: ThreadId;
  readonly reason: BotWatchEndReason;
  readonly startedByBot: boolean;
}

type WatchedSession = Pick<
  BotSession,
  "threadId" | "projectId" | "title" | "watching" | "environmentId" | "machine"
> & { readonly startedByBot?: boolean };

// Kept newline-separated in `last_wake_key`, which once held one key.
const decodeWakeKeys = (stored: string | null) =>
  stored === null || stored === "" ? [] : stored.split("\n");
const encodeWakeKeys = (keys: ReadonlyArray<string>) =>
  keys.length === 0 ? null : keys.join("\n");

export interface BotRecordInput {
  readonly id: BotId;
  readonly name: string;
  readonly pet: string;
  readonly instructions: string;
  readonly antiJobs: string;
  readonly threadId: ThreadId;
  readonly projectId: Bot["projectId"];
  readonly modelSelection: ModelSelection;
  readonly routineModelSelection: ModelSelection | null;
  readonly dailyRunCap: number | null;
  readonly voice?: BotVoice | null;
}

export type BotRecordPatch = Partial<
  Pick<
    Bot,
    | "name"
    | "pet"
    | "instructions"
    | "antiJobs"
    | "modelSelection"
    | "routineModelSelection"
    | "dailyRunCap"
    | "paused"
    | "muted"
    | "rememberWholeConversation"
    | "watchAll"
    | "voice"
    | "morningBrief"
    | "quietHours"
    | "reasoningLimit"
  >
>;

/** A user's or bot's emoji, added or taken off a message in the bot's thread. */
export interface MessageReactionChange {
  readonly botId: BotId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
  readonly emoji: string;
  readonly by: BotMessageReaction["by"];
  /** The message's start, kept so the bot can read back what was reacted to. */
  readonly excerpt: string;
  readonly on: boolean;
}

/** A bot on a linked machine, named as that machine names it. */
export interface RemoteBot {
  readonly name: string;
  readonly machine: string;
}

export interface ActivityStart {
  readonly botId: BotId;
  readonly trigger: BotRunTrigger;
  readonly runId: RunId | null;
  readonly scheduledTaskId?: ScheduledTaskId | undefined;
  readonly fromBotId?: BotId | undefined;
  /** A bot on a linked machine, for a run its request or answer started. */
  readonly fromRemoteBot?: RemoteBot | undefined;
  /** A bot that asked for this run; its reply is sent back to that bot. */
  readonly answerToBotId?: BotId | undefined;
  /** Set for a run refused before it started: paused, over its cap. */
  readonly skipped?: string;
  /** What woke a run nobody asked for, as `updateSource` names it, to weigh the user's answers by. */
  readonly source?: string;
  /** Why the run matters beyond its reply. A run that uses the daily cap's last slot gets one. */
  readonly notice?: BotRunNotice | undefined;
  /** What it works on, such as a routine's or a session's title, for saying what failed. */
  readonly about?: string | undefined;
  /** The user asked for it again, so it takes none of the day's runs. */
  readonly askedByUser?: boolean;
  /** The thread on this machine a tag's answer goes to. */
  readonly tagThreadId?: ThreadId | undefined;
}

const ACTIVITY_KEPT_PER_BOT = 500;
/** Marks the stand-in id of a routine that never ran. */
const MISSED_RUN_PREFIX = "missed:";
const AnswerFilesJson = Schema.fromJsonString(Schema.Array(Schema.String));
const decodeAnswerFiles = Schema.decodeUnknownOption(AnswerFilesJson);
const encodeAnswerFiles = Schema.encodeUnknownEffect(AnswerFilesJson);
const NoticeJson = Schema.fromJsonString(BotRunNotice);
const decodeNotice = Schema.decodeUnknownOption(NoticeJson);
const encodeNotice = Schema.encodeSync(NoticeJson);
const FailureJson = Schema.fromJsonString(BotRunFailure);
const decodeFailure = Schema.decodeUnknownOption(FailureJson);
const encodeFailure = Schema.encodeSync(FailureJson);
const readAnswerFiles = (json: string | null): ReadonlyArray<string> =>
  json === null ? [] : Option.getOrElse(decodeAnswerFiles(json), () => []);
// Enough for "what are you running"; older sessions are still normal threads. Watched ones are
// all listed, however many.
const SESSIONS_LISTED_PER_BOT = 20;
const ModelSelectionJson = Schema.fromJsonString(ModelSelection);
const decodeModelSelectionJson = Schema.decodeUnknownEffect(ModelSelectionJson);
const encodeModelSelectionJson = Schema.encodeSync(ModelSelectionJson);
const VoiceJson = Schema.fromJsonString(BotVoice);
// An unreadable voice reads as none rather than hiding the bot.
const decodeVoiceJson = Schema.decodeUnknownOption(VoiceJson);
const encodeVoiceJson = Schema.encodeSync(VoiceJson);
const encodeVoice = (voice: BotVoice | null) => (voice === null ? null : encodeVoiceJson(voice));
const MorningBriefJson = Schema.fromJsonString(BotMorningBrief);
const decodeMorningBriefJson = Schema.decodeUnknownOption(MorningBriefJson);
const encodeMorningBriefJson = Schema.encodeSync(MorningBriefJson);
const readMorningBrief = (json: string | null) =>
  json === null ? null : Option.getOrNull(decodeMorningBriefJson(json));
const QuietHoursJson = Schema.fromJsonString(BotQuietHours);
const decodeQuietHoursJson = Schema.decodeUnknownOption(QuietHoursJson);
const encodeQuietHoursJson = Schema.encodeSync(QuietHoursJson);
const readQuietHours = (json: string | null) =>
  json === null ? null : Option.getOrNull(decodeQuietHoursJson(json));
const BotNoticeJson = Schema.fromJsonString(BotNotice);
const decodeBotNoticeJson = Schema.decodeUnknownOption(BotNoticeJson);
const encodeBotNoticeJson = Schema.encodeSync(BotNoticeJson);
const ReplyChoicesJson = Schema.fromJsonString(BotReplyChoices);
const decodeReplyChoicesJson = Schema.decodeUnknownOption(ReplyChoicesJson);
const encodeReplyChoicesJson = Schema.encodeSync(ReplyChoicesJson);
const LastReplyJson = Schema.fromJsonString(BotLastReply);
const decodeLastReplyJson = Schema.decodeUnknownOption(LastReplyJson);
const encodeLastReplyJson = Schema.encodeSync(LastReplyJson);
// A bot thread with years of reactions still sends a small list.
const MESSAGE_REACTIONS_LISTED_PER_THREAD = 1_000;
const decodeBot = Schema.decodeUnknownEffect(Bot);
const decodeSession = Schema.decodeUnknownEffect(BotSession);
const decodeRecentRun = Schema.decodeUnknownEffect(BotRecentRunSchema);
// Thanks older than this no longer cheer the pet up.
const THANKS_WINDOW = { days: 3 } as const;
const OkRoutineJson = Schema.fromJsonString(BotOkRoutine);
const decodeOkRoutineJson = Schema.decodeUnknownOption(OkRoutineJson);
const encodeOkRoutineJson = Schema.encodeSync(OkRoutineJson);
const decodeOkCard = Schema.decodeUnknownOption(BotOkCard);
const OK_CARDS_LISTED_PER_THREAD = 200;
const okCardOf = (row: OkCardRow) =>
  decodeOkCard({
    id: row.card_id,
    botId: row.bot_id,
    threadId: row.thread_id,
    title: row.title,
    ...(row.detail === null ? {} : { detail: row.detail }),
    ...(row.link === null ? {} : { link: row.link }),
    ...(row.routine_json === null
      ? {}
      : Option.match(decodeOkRoutineJson(row.routine_json), {
          onNone: () => ({}),
          onSome: (routine) => ({ routine }),
        })),
    status: row.status,
    createdAt: row.created_at,
    answeredAt: row.answered_at,
  });
const followUpsOf = (row: SessionRow): BotFollowUps => ({
  count: row.follow_ups,
  sinceMs: row.follow_ups_since_ms,
});
const decodeActivity = Schema.decodeUnknownEffect(BotActivityEntry);
// Rows of a trigger since removed (`ui`, a bot's former page) stay stored but are not listed.
const isBotRunTrigger = Schema.is(BotRunTrigger);
const hasKnownTrigger = (row: { readonly trigger: string }) => isBotRunTrigger(row.trigger);
const MemoryFile = Schema.fromJsonString(Schema.Array(Schema.Unknown));
const decodeMemoryFile = Schema.decodeUnknownOption(MemoryFile);
const decodeMemoryNote = Schema.decodeUnknownOption(BotMemoryNote);

const botError = (message: string, botId?: BotId, cause?: unknown) =>
  new BotError({
    message,
    ...(botId === undefined ? {} : { botId }),
    ...(cause === undefined ? {} : { cause }),
  });

const nowIso = DateTime.now.pipe(Effect.map(DateTime.formatIso));
const isBotSkillName = Schema.is(BotSkillName);

/** Midnight of the server's local day, so a daily cap resets when the user's day does. */
const startOfLocalDay = DateTime.withCurrentZoneLocal(DateTime.nowInCurrentZone).pipe(
  Effect.map((now) => DateTime.formatIso(DateTime.toUtc(DateTime.startOf(now, "day")))),
);

/** Pure note edits so the caps are tested without a filesystem. */
export const addMemoryNote = (
  notes: ReadonlyArray<BotMemoryNote>,
  note: BotMemoryNote,
): ReadonlyArray<BotMemoryNote> | string => {
  if (note.text.length > BOT_MEMORY_NOTE_MAX_LENGTH)
    return `A note can be at most ${BOT_MEMORY_NOTE_MAX_LENGTH} characters. Shorten it or split it.`;
  if (notes.length >= BOT_MEMORY_MAX_NOTES)
    return `Memory is full (${BOT_MEMORY_MAX_NOTES} notes). Forget a note before adding another.`;
  return [...notes, note];
};

export const updateMemoryNote = (
  notes: ReadonlyArray<BotMemoryNote>,
  noteId: BotMemoryNoteId,
  text: string,
  updatedAt: string,
): ReadonlyArray<BotMemoryNote> | string => {
  if (text.length > BOT_MEMORY_NOTE_MAX_LENGTH)
    return `A note can be at most ${BOT_MEMORY_NOTE_MAX_LENGTH} characters. Shorten it or split it.`;
  if (!notes.some((note) => note.id === noteId)) return "No note has that id.";
  return notes.map((note) => (note.id === noteId ? { ...note, text, updatedAt } : note));
};

export class BotStore extends Context.Service<
  BotStore,
  {
    readonly botsRoot: string;
    readonly folderFor: (botId: BotId) => string;
    readonly artifactsFolderFor: (botId: BotId) => string;
    readonly list: () => Effect.Effect<ReadonlyArray<Bot>, BotError>;
    /** What the session index needs of every bot, without decoding the bots. */
    readonly listIndex: () => Effect.Effect<ReadonlyArray<BotIndexEntry>, BotError>;
    readonly get: (botId: BotId) => Effect.Effect<Bot | null, BotError>;
    readonly findByThreadId: (threadId: ThreadId) => Effect.Effect<Bot | null, BotError>;
    readonly insert: (input: BotRecordInput) => Effect.Effect<Bot, BotError>;
    readonly update: (botId: BotId, patch: BotRecordPatch) => Effect.Effect<Bot, BotError>;
    readonly remove: (botId: BotId) => Effect.Effect<void, BotError>;
    /** Points the bot at a new thread, keeping the one it replaces as `formerThreadId`. */
    readonly moveThread: (botId: BotId, threadId: ThreadId) => Effect.Effect<Bot, BotError>;
    /** Since when the user has the bot watching their screen; null stops it. */
    readonly setScreenWatch: (botId: BotId, since: string | null) => Effect.Effect<Bot, BotError>;
    /** Fires after any bot or activity change; subscribers re-read. */
    readonly changes: Stream.Stream<void>;
    /** The thread of each bot with news no run of that thread carries. */
    readonly newsChanges: Stream.Stream<ThreadId>;
    /** Runs the bot's chat leaves out, newest first, up to `BOT_HIDDEN_RUNS_LIMIT`. */
    readonly listHiddenRuns: (botId: BotId) => Effect.Effect<BotHiddenRunsResult, BotError>;
    /** The bot of each change to its hidden runs; subscribers re-read. */
    readonly hiddenRunChanges: Stream.Stream<BotId>;
    /** The bot's unattended runs that finished, or started if running, since `since`. */
    readonly listRunsSince: (
      botId: BotId,
      since: string,
    ) => Effect.Effect<ReadonlyArray<BotRecentRunSchema>, BotError>;
    readonly listMemory: (botId: BotId) => Effect.Effect<ReadonlyArray<BotMemoryNote>, BotError>;
    readonly addMemory: (botId: BotId, text: string) => Effect.Effect<BotMemoryNote, BotError>;
    readonly updateMemory: (
      botId: BotId,
      noteId: BotMemoryNoteId,
      text: string,
    ) => Effect.Effect<BotMemoryNote, BotError>;
    readonly deleteMemory: (
      botId: BotId,
      noteId: BotMemoryNoteId,
    ) => Effect.Effect<ReadonlyArray<BotMemoryNote>, BotError>;
    /** Skills with a SKILL.md in the bot's skills folder, by name, with their use counts. */
    readonly listSkills: (botId: BotId) => Effect.Effect<ReadonlyArray<BotSkill>, BotError>;
    /** A skill's SKILL.md and folders; counts one use. */
    readonly useSkill: (
      botId: BotId,
      name: BotSkillName,
    ) => Effect.Effect<
      {
        readonly instructions: string;
        readonly folder: string;
        readonly dataFolder: string;
        readonly uses: number;
      },
      BotError
    >;
    /** Removes the skill's folder and count, keeping its data; the skills left. */
    readonly deleteSkill: (
      botId: BotId,
      name: BotSkillName,
    ) => Effect.Effect<ReadonlyArray<BotSkill>, BotError>;
    readonly startActivity: (input: ActivityStart) => Effect.Effect<string, BotError>;
    /** Logs something the bot did to a session, or the server did for it, finished as written. */
    readonly logAction: (botId: BotId, text: string) => Effect.Effect<void, BotError>;
    readonly finishActivity: (input: {
      readonly activityId: string;
      readonly outcome: Extract<BotRunOutcome, "replied" | "answered" | "failed" | "stayed_quiet">;
      readonly reason?: string | null;
      /** When the run ended, if known; otherwise now. */
      readonly finishedAt?: string | null;
      /** With the outcome `failed`: why, for the user. */
      readonly failure?: Omit<BotRunFailure, "about"> | undefined;
    }) => Effect.Effect<void, BotError>;
    /**
     * Records a routine whose time passed while the server was off. Another miss of the same
     * routine with nothing run since moves that entry instead of adding one.
     */
    readonly noteMissedRoutine: (input: {
      readonly botId: BotId;
      readonly scheduledTaskId: ScheduledTaskId;
      readonly title: string;
    }) => Effect.Effect<void, BotError>;
    /** Takes a failed run to run it again; null when it cannot be, or was already. */
    readonly claimRetry: (botId: BotId, runId: RunId) => Effect.Effect<RetryClaim | null, BotError>;
    /** Gives a claimed run back, for one that did not start. */
    readonly releaseRetry: (activityId: string) => Effect.Effect<void, BotError>;
    /** Marks the unattended run as quiet; false when no unattended run of the bot has that id. */
    readonly markQuiet: (
      botId: BotId,
      runId: RunId,
      reason: string,
    ) => Effect.Effect<boolean, BotError>;
    readonly quietReason: (activityId: string) => Effect.Effect<string | null, BotError>;
    /** Notes why the bot's running unattended run matters; false when no such run is running. */
    readonly setNotice: (
      botId: BotId,
      runId: RunId,
      notice: BotRunNotice,
    ) => Effect.Effect<boolean, BotError>;
    /** News no unattended run carries; replaces the last. */
    readonly setBotNotice: (
      botId: BotId,
      notice: Omit<BotNotice, "at">,
    ) => Effect.Effect<void, BotError>;
    /** Drops the notice about this card, its own and its run's, once the card is answered. */
    readonly clearCardNotice: (botId: BotId, cardId: string) => Effect.Effect<void, BotError>;
    /** Answers the bot offers to its run's message; an empty list takes them away. */
    readonly setReplyChoices: (
      botId: BotId,
      choices: BotReplyChoices,
    ) => Effect.Effect<void, BotError>;
    /** Takes away the choices of any other run: the user wrote, or the bot runs again. */
    readonly clearReplyChoices: (
      botId: BotId,
      exceptRunId?: RunId,
    ) => Effect.Effect<void, BotError>;
    /** Keeps the bot's latest reply over a restart. Fires no change: `bots.subscribeLive` has it. */
    readonly setLastReply: (botId: BotId, reply: BotLastReply) => Effect.Effect<void, BotError>;
    readonly listLastReplies: () => Effect.Effect<ReadonlyMap<BotId, BotLastReply>, BotError>;
    /** Whether `runId` is one of the bot's unattended runs, running or finished. */
    readonly isUnattendedRun: (botId: BotId, runId: RunId) => Effect.Effect<boolean, BotError>;
    /**
     * Files to send back with the answer of the bot's running run another bot asked for; false
     * when that run is not one.
     */
    readonly addAnswerFiles: (
      botId: BotId,
      runId: RunId,
      files: ReadonlyArray<string>,
    ) => Effect.Effect<boolean, BotError>;
    readonly answerFiles: (activityId: string) => Effect.Effect<ReadonlyArray<string>, BotError>;
    readonly listActivity: (
      botId: BotId,
      limit: number,
    ) => Effect.Effect<ReadonlyArray<BotActivityEntry>, BotError>;
    readonly listRunningActivity: () => Effect.Effect<
      ReadonlyArray<
        BotActivityEntry & {
          readonly botId: BotId;
          readonly answerToBotId: BotId | null;
          readonly tagThreadId: ThreadId | null;
        }
      >,
      BotError
    >;
    /** Unattended runs the bot started since its local day began. */
    readonly countRunsToday: (botId: BotId) => Effect.Effect<number, BotError>;
    /** Records a thread the bot started; a thread already recorded keeps its row. */
    readonly recordSession: (
      botId: BotId,
      session: WatchedSession,
    ) => Effect.Effect<void, BotError>;
    /**
     * Starts or stops waking the bot for a thread, recording the thread if it is new.
     * `seenWakeKeys` mark transitions that already happened, so they wake nobody; null keeps the
     * ones remembered. `goal` undefined keeps the one set before.
     */
    readonly setWatching: (
      botId: BotId,
      session: WatchedSession,
      seenWakeKeys: ReadonlyArray<string> | null,
      goal?: string | null,
    ) => Effect.Effect<void, BotError>;
    /** Watches on, or with "let-go" the ones a bot let go until its session gets new work. */
    readonly listWatches: (
      which?: "watching" | "let-go",
    ) => Effect.Effect<ReadonlyArray<BotWatch>, BotError>;
    /** Watches here the server ended on its own and that can still come back. */
    readonly listEndedWatches: () => Effect.Effect<ReadonlyArray<EndedWatch>, BotError>;
    /** Any thread the bot started or watches, not only the newest listed with it. */
    readonly getSession: (
      botId: BotId,
      threadId: ThreadId,
    ) => Effect.Effect<BotSession | null, BotError>;
    /** Stops a watch, or one a bot let go, keeping why; false when there was none. */
    readonly endWatch: (
      botId: BotId,
      threadId: ThreadId,
      reason: BotWatchEndReason,
    ) => Effect.Effect<boolean, BotError>;
    /** Starts again a watch the server ended; false when there was none to bring back. */
    readonly reviveWatch: (botId: BotId, threadId: ThreadId) => Effect.Effect<boolean, BotError>;
    /** The bot acted on or read a thread it watches, so its watch does not end as idle yet. */
    readonly touchWatch: (botId: BotId, threadId: ThreadId) => Effect.Effect<void, BotError>;
    readonly setWakeKeys: (
      botId: BotId,
      threadId: ThreadId,
      keys: ReadonlyArray<string>,
    ) => Effect.Effect<void, BotError>;
    readonly setFollowUps: (
      botId: BotId,
      threadId: ThreadId,
      followUps: BotFollowUps,
    ) => Effect.Effect<void, BotError>;
    /** Adds or removes one reaction; false when it was already so. */
    readonly setMessageReaction: (
      change: MessageReactionChange,
    ) => Effect.Effect<boolean, BotError>;
    readonly listMessageReactions: (
      threadId: ThreadId,
    ) => Effect.Effect<ReadonlyArray<BotMessageReaction>, BotError>;
    /** The user's reactions on the bot's messages in the last day, newest first. */
    readonly recentUserReactions: (
      botId: BotId,
      limit: number,
    ) => Effect.Effect<
      ReadonlyArray<{ readonly emoji: string; readonly excerpt: string }>,
      BotError
    >;
    /** Records the user's emoji on a proactive run's reply, or takes it off. */
    readonly noteUpdateReaction: (
      botId: BotId,
      runId: RunId,
      emoji: string,
      on: boolean,
    ) => Effect.Effect<void, BotError>;
    /** Marks the proactive runs that finished shortly before the user wrote in the bot's chat. */
    readonly noteUserReply: (botId: BotId) => Effect.Effect<void, BotError>;
    /** The latest proactive runs from `source` that said something, newest first. */
    readonly recentSourceUpdates: (
      botId: BotId,
      source: string,
      limit: number,
    ) => Effect.Effect<ReadonlyArray<SourceUpdate>, BotError>;
    /** The thread of each reaction change; subscribers re-read it. */
    readonly messageReactionChanges: Stream.Stream<ThreadId>;
    /** Records a thank-you message from the user, once per message. */
    readonly noteThanks: (botId: BotId, messageId: MessageId) => Effect.Effect<void, BotError>;
    readonly insertOkCard: (input: OkCardInput) => Effect.Effect<BotOkCard, BotError>;
    /** Answers a pending card once; null when it is not pending, so a second tap does nothing. */
    readonly answerOkCard: (
      botId: BotId,
      cardId: string,
      status: Exclude<BotOkCard["status"], "pending">,
    ) => Effect.Effect<BotOkCard | null, BotError>;
    /**
     * Puts an answered card back to pending: an approval that could not be carried out, or a
     * decline the user takes back. False when it is not in that state.
     */
    readonly reopenOkCard: (
      botId: BotId,
      cardId: string,
      from: Exclude<BotOkCard["status"], "pending">,
    ) => Effect.Effect<boolean, BotError>;
    readonly listOkCards: (threadId: ThreadId) => Effect.Effect<ReadonlyArray<BotOkCard>, BotError>;
    /** Titles of the cards the user declined since `since`, newest first. */
    readonly declinedOkTitles: (
      botId: BotId,
      since: string,
    ) => Effect.Effect<ReadonlyArray<string>, BotError>;
    /** The thread of each card change; subscribers re-read it. */
    readonly okCardChanges: Stream.Stream<ThreadId>;
    /** Bots with a morning brief, and when each last sent one or had it turned on. */
    readonly listMorningBriefs: () => Effect.Effect<
      ReadonlyArray<{
        readonly botId: BotId;
        readonly brief: BotMorningBrief;
        readonly lastAtMs: number;
      }>,
      BotError
    >;
    readonly markMorningBriefSent: (botId: BotId, at: string) => Effect.Effect<void, BotError>;
    /** Bots with quiet hours, and until when what they held back has been told. */
    readonly listQuietHours: () => Effect.Effect<
      ReadonlyArray<{
        readonly botId: BotId;
        readonly quietHours: BotQuietHours;
        readonly toldAtMs: number;
      }>,
      BotError
    >;
    readonly markQuietHoursTold: (botId: BotId, at: string) => Effect.Effect<void, BotError>;
    /** Which patterns noticed across sessions, by key, the bot was not told of yet. */
    readonly untoldNotices: (
      botId: BotId,
      keys: ReadonlyArray<string>,
    ) => Effect.Effect<ReadonlyArray<string>, BotError>;
    readonly markNoticesTold: (
      botId: BotId,
      keys: ReadonlyArray<string>,
    ) => Effect.Effect<void, BotError>;
  } & ThreadNotesStore
>()("t3/bots/BotStore") {}

export interface OkCardInput {
  readonly botId: BotId;
  readonly threadId: ThreadId;
  readonly title: string;
  readonly detail?: string | undefined;
  readonly link?: string | undefined;
  readonly routine?: BotOkRoutine | undefined;
}

interface OkCardRow {
  readonly card_id: string;
  readonly bot_id: string;
  readonly thread_id: string;
  readonly title: string;
  readonly detail: string | null;
  readonly link: string | null;
  readonly routine_json: string | null;
  readonly status: string;
  readonly created_at: string;
  readonly answered_at: string | null;
}

const make = Effect.gen(function* () {
  const sql = yield* SqlClient.SqlClient;
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const random = yield* SecureRandom.SecureRandom;
  const config = yield* ServerConfig.ServerConfig;
  const botsRoot = path.join(config.baseDir, "bots");
  // Replayed, so a change between a subscriber's first read and its subscription is not lost.
  const changesPubSub = yield* PubSub.sliding<void>({ capacity: 1, replay: 1 });
  const notify = PubSub.publish(changesPubSub, undefined).pipe(Effect.asVoid);
  // Replayed, as a routine missed while the server was off is noted before the relay listens.
  const newsPubSub = yield* PubSub.unbounded<ThreadId>({ replay: 16 });
  const notifyNews = (botId: BotId) =>
    sql<{ thread_id: string }>`SELECT thread_id FROM bots WHERE bot_id = ${botId}`.pipe(
      NodeSqliteClient.readOnly,
      Effect.flatMap((rows) =>
        Effect.forEach(rows, (row) => PubSub.publish(newsPubSub, row.thread_id as ThreadId), {
          discard: true,
        }),
      ),
      Effect.ignore({ log: true }),
    );
  // One writer for every memory file: reads and writes are tiny, and this keeps a
  // read-modify-write from losing a concurrent note.
  const memoryLock = yield* Semaphore.make(1);

  // Created here, not by a numbered migration: this fork merges upstream's migrations, whose ids
  // the migrator refuses to see recorded under another name.
  yield* sql`
    CREATE TABLE IF NOT EXISTS bots (
      bot_id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      pet TEXT NOT NULL,
      instructions TEXT NOT NULL,
      anti_jobs TEXT NOT NULL,
      thread_id TEXT NOT NULL UNIQUE,
      project_id TEXT NOT NULL,
      model_selection_json TEXT NOT NULL,
      routine_model_selection_json TEXT,
      daily_run_cap INTEGER,
      paused INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL
    )
  `.pipe(Effect.orDie);
  // Columns added after the table first shipped, for tables an earlier build created.
  const botColumns = yield* sql<{ name: string }>`PRAGMA table_info(bots)`.pipe(Effect.orDie);
  if (!botColumns.some((column) => column.name === "muted")) {
    yield* sql`ALTER TABLE bots ADD COLUMN muted INTEGER NOT NULL DEFAULT 0`.pipe(Effect.orDie);
  }
  if (!botColumns.some((column) => column.name === "remember_whole_conversation")) {
    yield* sql`ALTER TABLE bots ADD COLUMN remember_whole_conversation INTEGER NOT NULL DEFAULT 0`.pipe(
      Effect.orDie,
    );
  }
  if (!botColumns.some((column) => column.name === "former_thread_id")) {
    yield* sql`ALTER TABLE bots ADD COLUMN former_thread_id TEXT`.pipe(Effect.orDie);
  }
  if (!botColumns.some((column) => column.name === "watch_all")) {
    yield* sql`ALTER TABLE bots ADD COLUMN watch_all TEXT NOT NULL DEFAULT 'off'`.pipe(
      Effect.orDie,
    );
  }
  if (!botColumns.some((column) => column.name === "voice_json")) {
    yield* sql`ALTER TABLE bots ADD COLUMN voice_json TEXT`.pipe(Effect.orDie);
  }
  if (!botColumns.some((column) => column.name === "morning_brief_json")) {
    yield* sql`ALTER TABLE bots ADD COLUMN morning_brief_json TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bots ADD COLUMN morning_brief_last_at TEXT`.pipe(Effect.orDie);
  }
  if (!botColumns.some((column) => column.name === "screen_watch_since")) {
    yield* sql`ALTER TABLE bots ADD COLUMN screen_watch_since TEXT`.pipe(Effect.orDie);
  }
  if (!botColumns.some((column) => column.name === "reasoning_limit")) {
    yield* sql`ALTER TABLE bots ADD COLUMN reasoning_limit TEXT NOT NULL DEFAULT 'xhigh'`.pipe(
      Effect.orDie,
    );
  }
  if (!botColumns.some((column) => column.name === "quiet_hours_json")) {
    yield* sql`ALTER TABLE bots ADD COLUMN quiet_hours_json TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bots ADD COLUMN quiet_hours_told_at TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bots ADD COLUMN notice_json TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bots ADD COLUMN reply_choices_json TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bots ADD COLUMN last_reply_json TEXT`.pipe(Effect.orDie);
  }
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_message_reactions (
      bot_id TEXT NOT NULL,
      thread_id TEXT NOT NULL,
      message_id TEXT NOT NULL,
      emoji TEXT NOT NULL,
      by TEXT NOT NULL,
      excerpt TEXT NOT NULL,
      created_at TEXT NOT NULL,
      PRIMARY KEY (thread_id, message_id, by, emoji)
    )
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE INDEX IF NOT EXISTS idx_bot_message_reactions_bot_created
    ON bot_message_reactions(bot_id, created_at)
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_thanks (
      message_id TEXT PRIMARY KEY,
      bot_id TEXT NOT NULL,
      at TEXT NOT NULL
    )
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_activity (
      activity_id TEXT PRIMARY KEY,
      bot_id TEXT NOT NULL,
      trigger TEXT NOT NULL,
      outcome TEXT NOT NULL,
      started_at TEXT NOT NULL,
      finished_at TEXT,
      reason TEXT,
      run_id TEXT,
      scheduled_task_id TEXT,
      from_bot_id TEXT
    )
  `.pipe(Effect.orDie);
  // Added after the table first shipped on this branch, so older databases gain it here.
  const activityColumns = yield* sql<{ name: string }>`PRAGMA table_info(bot_activity)`.pipe(
    Effect.orDie,
  );
  if (!activityColumns.some((column) => column.name === "answer_to_bot_id")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN answer_to_bot_id TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "answer_files_json")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN answer_files_json TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "tag_thread_id")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN tag_thread_id TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "skip_count")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN skip_count INTEGER`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "notice_json")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN notice_json TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "from_remote_bot")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN from_remote_bot TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_activity ADD COLUMN from_remote_machine TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "source")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN source TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_activity ADD COLUMN user_reaction TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_activity ADD COLUMN user_replied_at TEXT`.pipe(Effect.orDie);
  }
  if (!activityColumns.some((column) => column.name === "failure_json")) {
    yield* sql`ALTER TABLE bot_activity ADD COLUMN about TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_activity ADD COLUMN failure_json TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_activity ADD COLUMN retried INTEGER`.pipe(Effect.orDie);
    // Set for a run the user asked for again and a routine that never ran: neither is one of the
    // day's runs.
    yield* sql`ALTER TABLE bot_activity ADD COLUMN uncounted INTEGER`.pipe(Effect.orDie);
  }
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_sessions (
      bot_id TEXT NOT NULL,
      thread_id TEXT NOT NULL,
      project_id TEXT NOT NULL,
      title TEXT NOT NULL,
      started_at TEXT NOT NULL,
      watching INTEGER NOT NULL DEFAULT 0,
      last_wake_key TEXT,
      PRIMARY KEY (bot_id, thread_id)
    )
  `.pipe(Effect.orDie);
  const sessionColumns = yield* sql<{ name: string }>`PRAGMA table_info(bot_sessions)`.pipe(
    Effect.orDie,
  );
  if (!sessionColumns.some((column) => column.name === "goal")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN goal TEXT`.pipe(Effect.orDie);
  }
  if (!sessionColumns.some((column) => column.name === "follow_ups")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN follow_ups INTEGER NOT NULL DEFAULT 0`.pipe(
      Effect.orDie,
    );
  }
  // Rows from before this column were sessions the bot launched, the only kind it listed then.
  if (!sessionColumns.some((column) => column.name === "started_by_bot")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN started_by_bot INTEGER NOT NULL DEFAULT 1`.pipe(
      Effect.orDie,
    );
  }
  if (!sessionColumns.some((column) => column.name === "follow_ups_since_ms")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN follow_ups_since_ms INTEGER`.pipe(Effect.orDie);
  }
  if (!sessionColumns.some((column) => column.name === "environment_id")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN environment_id TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN machine TEXT`.pipe(Effect.orDie);
  }
  if (!sessionColumns.some((column) => column.name === "ended_reason")) {
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN ended_reason TEXT`.pipe(Effect.orDie);
    yield* sql`ALTER TABLE bot_sessions ADD COLUMN touched_at TEXT`.pipe(Effect.orDie);
  }
  yield* sql`
    CREATE INDEX IF NOT EXISTS idx_bot_activity_bot_started
    ON bot_activity(bot_id, started_at)
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_ok_cards (
      card_id TEXT PRIMARY KEY,
      bot_id TEXT NOT NULL,
      thread_id TEXT NOT NULL,
      title TEXT NOT NULL,
      detail TEXT,
      link TEXT,
      routine_json TEXT,
      status TEXT NOT NULL,
      created_at TEXT NOT NULL,
      answered_at TEXT
    )
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE INDEX IF NOT EXISTS idx_bot_ok_cards_thread_created
    ON bot_ok_cards(thread_id, created_at)
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_notices (
      bot_id TEXT NOT NULL,
      notice_key TEXT NOT NULL,
      noticed_at TEXT NOT NULL,
      PRIMARY KEY (bot_id, notice_key)
    )
  `.pipe(Effect.orDie);

  // Its own table, kept as long as the bot: the activity log forgets old runs, and a hidden run
  // must not come back into the chat.
  const [hiddenRunsTable] = yield* sql<{ name: string }>`
    SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'bot_hidden_runs'
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_hidden_runs (
      bot_id TEXT NOT NULL,
      run_id TEXT NOT NULL,
      kind TEXT NOT NULL,
      at TEXT NOT NULL,
      PRIMARY KEY (bot_id, run_id, kind)
    )
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE INDEX IF NOT EXISTS idx_bot_hidden_runs_bot_at ON bot_hidden_runs(bot_id, at)
  `.pipe(Effect.orDie);
  if (hiddenRunsTable === undefined) {
    yield* sql`
      INSERT OR IGNORE INTO bot_hidden_runs (bot_id, run_id, kind, at)
      SELECT bot_id, run_id, CASE WHEN trigger = 'task' AND outcome <> 'stayed_quiet'
          THEN 'prompt' ELSE 'whole' END, started_at
      FROM bot_activity
      WHERE run_id IS NOT NULL
        AND (outcome = 'stayed_quiet' OR trigger IN ('tag', 'task'))
        AND outcome NOT IN ('skipped', 'acted')
    `.pipe(Effect.orDie);
  }

  // Skills are folders the bot writes itself; only their use counts live here.
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_skill_uses (
      bot_id TEXT NOT NULL,
      name TEXT NOT NULL,
      uses INTEGER NOT NULL,
      last_used_at TEXT NOT NULL,
      PRIMARY KEY (bot_id, name)
    )
  `.pipe(Effect.orDie);

  const folderFor = (botId: BotId) => path.join(botsRoot, botId);
  const artifactsFolderFor = (botId: BotId) => path.join(folderFor(botId), "artifacts");
  const memoryPath = (botId: BotId) => path.join(folderFor(botId), "memory.json");
  // Where `npx skills add` installs in the bot's folder, so skills.sh skills land in place.
  const skillsFolderFor = (botId: BotId) => path.join(folderFor(botId), ".agents", "skills");
  const skillDataFolderFor = (botId: BotId, name: BotSkillName) =>
    path.join(folderFor(botId), "data", name);

  const sessionOf = (session: SessionRow, nowMs: number) => ({
    threadId: session.thread_id,
    projectId: session.project_id,
    title: session.title,
    startedAt: session.started_at,
    watching: session.watching === 1,
    // A watch the bot let go reads as stopped by hand; clients have no word for it.
    ...(session.watching === 1 || session.ended_reason === null || session.ended_reason === "bot"
      ? {}
      : { watchEnded: session.ended_reason }),
    startedByBot: session.started_by_bot === 1,
    goal: session.goal,
    followUpsToday: Math.min(
      followUpsInWindow(followUpsOf(session), nowMs),
      BOT_WATCH_DAILY_FOLLOW_UP_LIMIT,
    ),
    ...(session.environment_id === null
      ? {}
      : { environmentId: session.environment_id, machine: session.machine ?? "" }),
  });

  const recentRunOf = (run: RecentRunRow) => {
    const notice = run.notice_json === null ? Option.none() : decodeNotice(run.notice_json);
    const failure = run.failure_json === null ? Option.none() : decodeFailure(run.failure_json);
    return {
      runId: run.run_id,
      trigger: run.trigger,
      outcome: run.outcome,
      at: run.at,
      ...(Option.isSome(notice) ? { notice: notice.value } : {}),
      ...(Option.isSome(failure)
        ? {
            failure: {
              ...failure.value,
              ...(run.about === null ? {} : { about: run.about }),
              retryable: failure.value.retryable && run.retried === null,
            },
          }
        : {}),
      ...(run.answer_to_bot_id === null ? {} : { askedBy: run.answer_to_bot_id }),
    };
  };

  // One query per table for every bot read at once, not five per bot.
  const decodeRows = Effect.fnUntraced(function* (rows: ReadonlyArray<BotRow>) {
    if (rows.length === 0) return [];
    const botIds = rows.map((row) => row.bot_id);
    const recent = yield* sql<RecentRunRow & { bot_id: string }>`
      SELECT bot_id, run_id, trigger, outcome, at, notice_json, answer_to_bot_id, about,
        failure_json, retried
      FROM (
        SELECT bot_id, run_id, trigger, outcome, COALESCE(finished_at, started_at) AS at,
          notice_json, answer_to_bot_id, about, failure_json, retried,
          ROW_NUMBER() OVER (
            PARTITION BY bot_id ORDER BY COALESCE(finished_at, started_at) DESC
          ) AS position
        FROM bot_activity
        WHERE ${sql.in("bot_id", botIds)} AND run_id IS NOT NULL
          AND outcome IN ('running', 'replied', 'answered', 'stayed_quiet', 'failed')
      ) WHERE position <= ${BOT_RECENT_RUNS_LIMIT}
      ORDER BY at DESC
    `.pipe(NodeSqliteClient.readOnly);
    const sessions = yield* sql<SessionRow>`
      SELECT * FROM (
        SELECT *, ROW_NUMBER() OVER (PARTITION BY bot_id ORDER BY started_at DESC) AS position
        FROM bot_sessions
        WHERE ${sql.in("bot_id", botIds)} AND ended_reason IS NOT 'deleted'
      ) WHERE position <= ${SESSIONS_LISTED_PER_BOT} OR watching = 1
      ORDER BY started_at DESC
    `.pipe(NodeSqliteClient.readOnly);
    const now = yield* DateTime.now;
    const nowMs = DateTime.toEpochMillis(now);
    const thanksSince = DateTime.formatIso(DateTime.subtract(now, THANKS_WINDOW));
    const reactionEmoji = yield* sql<{ bot_id: string; emoji: string }>`
      SELECT bot_id, emoji FROM bot_message_reactions
      WHERE ${sql.in("bot_id", botIds)} AND by = 'user' AND created_at >= ${thanksSince}
    `.pipe(NodeSqliteClient.readOnly);
    const thankYous = yield* sql<{ bot_id: string; count: number }>`
      SELECT bot_id, COUNT(*) AS count FROM bot_thanks
      WHERE ${sql.in("bot_id", botIds)} AND at >= ${thanksSince}
      GROUP BY bot_id
    `.pipe(NodeSqliteClient.readOnly);
    const pendingOks = yield* sql<{ thread_id: string; count: number }>`
      SELECT thread_id, COUNT(*) AS count FROM bot_ok_cards
      WHERE ${sql.in(
        "thread_id",
        rows.map((row) => row.thread_id),
      )} AND status = 'pending'
      GROUP BY thread_id
    `.pipe(NodeSqliteClient.readOnly);
    const dayStart = yield* startOfLocalDay;
    const runsToday = yield* sql<{ bot_id: string; count: number }>`
      SELECT bot_id, COUNT(*) AS count FROM bot_activity
      WHERE ${sql.in("bot_id", botIds)} AND started_at >= ${dayStart}
        AND outcome NOT IN ('skipped', 'acted') AND uncounted IS NULL
      GROUP BY bot_id
    `.pipe(NodeSqliteClient.readOnly);
    const groupBy = <T>(items: ReadonlyArray<T>, key: (item: T) => string) => {
      const groups = new Map<string, Array<T>>();
      for (const item of items) groups.set(key(item), [...(groups.get(key(item)) ?? []), item]);
      return groups;
    };
    const runsByBot = groupBy(recent, (run) => run.bot_id);
    const sessionsByBot = groupBy(sessions, (session) => session.bot_id);
    const thanksEmojiByBot = new Map<string, number>();
    for (const { bot_id, emoji } of reactionEmoji) {
      if (isThanksEmoji(emoji))
        thanksEmojiByBot.set(bot_id, (thanksEmojiByBot.get(bot_id) ?? 0) + 1);
    }
    const thankYousByBot = new Map(thankYous.map((row) => [row.bot_id, row.count]));
    const pendingOksByThread = new Map(pendingOks.map((row) => [row.thread_id, row.count]));
    const runsTodayByBot = new Map(runsToday.map((row) => [row.bot_id, row.count]));
    const bots: Array<Bot> = [];
    for (const row of rows) {
      const thanks =
        (thanksEmojiByBot.get(row.bot_id) ?? 0) + (thankYousByBot.get(row.bot_id) ?? 0);
      const pending = pendingOksByThread.get(row.thread_id) ?? 0;
      const notice =
        row.notice_json === null
          ? undefined
          : Option.getOrUndefined(decodeBotNoticeJson(row.notice_json));
      const replyChoices =
        row.reply_choices_json === null
          ? undefined
          : Option.getOrUndefined(decodeReplyChoicesJson(row.reply_choices_json));
      const bot = yield* Effect.gen(function* () {
        return yield* decodeBot({
          id: row.bot_id,
          name: row.name,
          pet: row.pet,
          instructions: row.instructions,
          antiJobs: row.anti_jobs,
          threadId: row.thread_id,
          projectId: row.project_id,
          folder: folderFor(row.bot_id as BotId),
          modelSelection: yield* decodeModelSelectionJson(row.model_selection_json),
          routineModelSelection:
            row.routine_model_selection_json === null
              ? null
              : yield* decodeModelSelectionJson(row.routine_model_selection_json),
          dailyRunCap: row.daily_run_cap,
          paused: row.paused === 1,
          muted: row.muted === 1,
          rememberWholeConversation: row.remember_whole_conversation === 1,
          watchAll: row.watch_all,
          voice: row.voice_json === null ? null : Option.getOrNull(decodeVoiceJson(row.voice_json)),
          morningBrief: readMorningBrief(row.morning_brief_json),
          quietHours: readQuietHours(row.quiet_hours_json),
          reasoningLimit: row.reasoning_limit,
          ...(row.screen_watch_since === null
            ? {}
            : { screenWatch: { since: row.screen_watch_since } }),
          ...(row.former_thread_id === null ? {} : { formerThreadId: row.former_thread_id }),
          ...(thanks === 0 ? {} : { thanks }),
          createdAt: row.created_at,
          updatedAt: row.updated_at,
          ...(pending === 0 ? {} : { pendingOks: pending }),
          runsToday: runsTodayByBot.get(row.bot_id) ?? 0,
          ...(notice === undefined ? {} : { notice }),
          ...(replyChoices === undefined ? {} : { replyChoices }),
          recentRuns: (runsByBot.get(row.bot_id) ?? []).map(recentRunOf),
          sessions: (sessionsByBot.get(row.bot_id) ?? []).map((session) =>
            sessionOf(session, nowMs),
          ),
        });
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Skipping undecodable bot row", { botId: row.bot_id, cause }).pipe(
            Effect.as(null),
          ),
        ),
      );
      if (bot !== null) bots.push(bot);
    }
    return bots;
  });

  const list: BotStore["Service"]["list"] = Effect.fn("BotStore.list")(
    function* () {
      const rows = yield* sql<BotRow>`SELECT * FROM bots ORDER BY created_at ASC, bot_id ASC`.pipe(
        NodeSqliteClient.readOnly,
      );
      return yield* decodeRows(rows);
    },
    Effect.mapError((cause) => botError("Could not list bots.", undefined, cause)),
  );

  const listIndex: BotStore["Service"]["listIndex"] = Effect.fn("BotStore.listIndex")(
    function* () {
      const rows = yield* sql<{
        bot_id: BotId;
        thread_id: ThreadId;
        project_id: ProjectId;
        watch_all: BotWatchAll;
        paused: number;
      }>`SELECT bot_id, thread_id, project_id, watch_all, paused FROM bots`.pipe(
        NodeSqliteClient.readOnly,
      );
      return rows.map((row) => ({
        botId: row.bot_id,
        threadId: row.thread_id,
        projectId: row.project_id,
        watchAll: row.watch_all,
        paused: row.paused === 1,
      }));
    },
    Effect.mapError((cause) => botError("Could not list bots.", undefined, cause)),
  );

  const hiddenRunChangesPubSub = yield* PubSub.sliding<BotId>(64);

  const listHiddenRuns: BotStore["Service"]["listHiddenRuns"] = Effect.fn(
    "BotStore.listHiddenRuns",
  )(
    function* (botId) {
      const rows = yield* sql<{ run_id: RunId; kind: string }>`
        SELECT run_id, kind FROM bot_hidden_runs WHERE bot_id = ${botId}
        ORDER BY at DESC, run_id DESC LIMIT ${BOT_HIDDEN_RUNS_LIMIT}
      `.pipe(NodeSqliteClient.readOnly);
      return {
        whole: rows.filter((row) => row.kind === "whole").map((row) => row.run_id),
        prompts: rows.filter((row) => row.kind === "prompt").map((row) => row.run_id),
      };
    },
    (effect, botId) =>
      effect.pipe(
        Effect.mapError((cause) => botError("Could not read the bot's runs.", botId, cause)),
      ),
  );

  const listRunsSince: BotStore["Service"]["listRunsSince"] = Effect.fn("BotStore.listRunsSince")(
    function* (botId, since) {
      const rows = yield* sql<RecentRunRow>`
        SELECT run_id, trigger, outcome, COALESCE(finished_at, started_at) AS at, notice_json,
          answer_to_bot_id, about, failure_json, retried
        FROM bot_activity
        WHERE bot_id = ${botId} AND run_id IS NOT NULL
          AND outcome IN ('running', 'replied', 'answered', 'stayed_quiet', 'failed')
          AND COALESCE(finished_at, started_at) >= ${since}
        ORDER BY at DESC
      `.pipe(NodeSqliteClient.readOnly);
      return yield* Effect.forEach(rows, (row) => decodeRecentRun(recentRunOf(row)));
    },
    (effect, botId) =>
      effect.pipe(
        Effect.mapError((cause) => botError("Could not read the bot's runs.", botId, cause)),
      ),
  );

  const getWhere = (
    label: string,
    query: Effect.Effect<ReadonlyArray<BotRow>, SqlError.SqlError>,
    botId?: BotId,
  ) =>
    query.pipe(
      Effect.flatMap(decodeRows),
      Effect.map((bots) => bots[0] ?? null),
      Effect.mapError((cause) => botError(label, botId, cause)),
    );

  const get: BotStore["Service"]["get"] = Effect.fn("BotStore.get")(function* (botId) {
    return yield* getWhere(
      "Could not read the bot.",
      sql<BotRow>`SELECT * FROM bots WHERE bot_id = ${botId}`.pipe(NodeSqliteClient.readOnly),
      botId,
    );
  });

  const findByThreadId: BotStore["Service"]["findByThreadId"] = Effect.fn(
    "BotStore.findByThreadId",
  )(function* (threadId) {
    return yield* getWhere(
      "Could not read the bot.",
      sql<BotRow>`SELECT * FROM bots WHERE thread_id = ${threadId}`.pipe(NodeSqliteClient.readOnly),
    );
  });

  const requireBot = (botId: BotId) =>
    get(botId).pipe(
      Effect.filterOrFail(
        (bot): bot is Bot => bot !== null,
        () => botError("That bot no longer exists.", botId),
      ),
    );

  const insert: BotStore["Service"]["insert"] = Effect.fn("BotStore.insert")(function* (input) {
    const at = yield* nowIso;
    yield* sql`
      INSERT INTO bots (
        bot_id, name, pet, instructions, anti_jobs, thread_id, project_id,
        model_selection_json, routine_model_selection_json, daily_run_cap, paused,
        voice_json, created_at, updated_at
      ) VALUES (
        ${input.id}, ${input.name}, ${input.pet}, ${input.instructions}, ${input.antiJobs},
        ${input.threadId}, ${input.projectId}, ${encodeModelSelectionJson(input.modelSelection)},
        ${input.routineModelSelection === null ? null : encodeModelSelectionJson(input.routineModelSelection)},
        ${input.dailyRunCap}, 0, ${encodeVoice(input.voice ?? null)}, ${at}, ${at}
      )
    `.pipe(Effect.mapError((cause) => botError("Could not save the bot.", input.id, cause)));
    yield* notify;
    return yield* requireBot(input.id);
  });

  const update: BotStore["Service"]["update"] = Effect.fn("BotStore.update")(
    function* (botId, patch) {
      const current = yield* requireBot(botId);
      const next = { ...current, ...patch };
      const at = yield* nowIso;
      yield* sql`
        UPDATE bots SET
          name = ${next.name},
          pet = ${next.pet},
          instructions = ${next.instructions},
          anti_jobs = ${next.antiJobs},
          model_selection_json = ${encodeModelSelectionJson(next.modelSelection)},
          routine_model_selection_json = ${next.routineModelSelection === null ? null : encodeModelSelectionJson(next.routineModelSelection)},
          daily_run_cap = ${next.dailyRunCap},
          paused = ${next.paused ? 1 : 0},
          muted = ${next.muted ? 1 : 0},
          remember_whole_conversation = ${next.rememberWholeConversation ? 1 : 0},
          watch_all = ${next.watchAll},
          voice_json = ${encodeVoice(next.voice)},
          morning_brief_json = ${next.morningBrief === null ? null : encodeMorningBriefJson(next.morningBrief)},
          morning_brief_last_at = CASE WHEN ${patch.morningBrief === undefined ? 0 : 1} = 1
            THEN ${at} ELSE morning_brief_last_at END,
          quiet_hours_json = ${next.quietHours === null ? null : encodeQuietHoursJson(next.quietHours)},
          quiet_hours_told_at = CASE WHEN ${patch.quietHours === undefined ? 0 : 1} = 1
            THEN ${at} ELSE quiet_hours_told_at END,
          reasoning_limit = ${next.reasoningLimit},
          updated_at = ${at}
        WHERE bot_id = ${botId}
      `.pipe(Effect.mapError((cause) => botError("Could not save the bot.", botId, cause)));
      yield* notify;
      return yield* requireBot(botId);
    },
  );

  const setScreenWatch: BotStore["Service"]["setScreenWatch"] = Effect.fn(
    "BotStore.setScreenWatch",
  )(function* (botId, since) {
    yield* sql`UPDATE bots SET screen_watch_since = ${since} WHERE bot_id = ${botId}`.pipe(
      Effect.mapError((cause) => botError("Could not save the bot.", botId, cause)),
    );
    yield* notify;
    return yield* requireBot(botId);
  });

  const moveThread: BotStore["Service"]["moveThread"] = Effect.fn("BotStore.moveThread")(
    function* (botId, threadId) {
      const at = yield* nowIso;
      yield* sql`
        UPDATE bots SET former_thread_id = thread_id, thread_id = ${threadId}, updated_at = ${at},
          notice_json = NULL, reply_choices_json = NULL, last_reply_json = NULL
        WHERE bot_id = ${botId}
      `.pipe(Effect.mapError((cause) => botError("Could not save the bot.", botId, cause)));
      yield* notify;
      return yield* requireBot(botId);
    },
  );

  const remove: BotStore["Service"]["remove"] = Effect.fn("BotStore.remove")(function* (botId) {
    yield* sql
      .withTransaction(
        Effect.gen(function* () {
          yield* sql`DELETE FROM bot_activity WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_sessions WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_message_reactions WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_thanks WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_ok_cards WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_notices WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_hidden_runs WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bot_skill_uses WHERE bot_id = ${botId}`;
          yield* sql`DELETE FROM bots WHERE bot_id = ${botId}`;
        }),
      )
      .pipe(Effect.mapError((cause) => botError("Could not delete the bot.", botId, cause)));
    yield* notify;
  });

  // An unreadable or hand-edited file keeps its readable notes instead of failing the bot.
  const readNotes = Effect.fnUntraced(function* (botId: BotId) {
    const text = yield* fileSystem.readFileString(memoryPath(botId)).pipe(
      Effect.catchIf(
        (error) => error.reason._tag === "NotFound",
        () => Effect.succeed("[]"),
      ),
      Effect.mapError((cause) => botError("Could not read the bot's memory.", botId, cause)),
    );
    const raw = decodeMemoryFile(text);
    if (raw._tag === "None") return [];
    return raw.value.flatMap((entry) => {
      const note = decodeMemoryNote(entry);
      return note._tag === "Some" ? [note.value] : [];
    });
  });

  const writeNotes = (botId: BotId, notes: ReadonlyArray<BotMemoryNote>) =>
    writeFileStringAtomically({
      filePath: memoryPath(botId),
      contents: `${JSON.stringify(notes, null, 2)}\n`,
    }).pipe(
      Effect.provideService(FileSystem.FileSystem, fileSystem),
      Effect.provideService(Path.Path, path),
      Effect.mapError((cause) => botError("Could not save the bot's memory.", botId, cause)),
    );

  const editNotes = <A>(
    botId: BotId,
    edit: (
      notes: ReadonlyArray<BotMemoryNote>,
      at: string,
    ) => Effect.Effect<
      { readonly notes: ReadonlyArray<BotMemoryNote>; readonly result: A },
      BotError
    >,
  ) =>
    memoryLock.withPermits(1)(
      Effect.gen(function* () {
        yield* requireBot(botId);
        const notes = yield* readNotes(botId);
        const { notes: next, result } = yield* edit(notes, yield* nowIso);
        yield* writeNotes(botId, next);
        return result;
      }),
    );

  const applied = (
    botId: BotId,
    next: ReadonlyArray<BotMemoryNote> | string,
  ): Effect.Effect<ReadonlyArray<BotMemoryNote>, BotError> =>
    typeof next === "string" ? Effect.fail(botError(next, botId)) : Effect.succeed(next);

  const listMemory: BotStore["Service"]["listMemory"] = Effect.fn("BotStore.listMemory")(
    function* (botId) {
      return yield* readNotes(botId);
    },
  );

  const addMemory: BotStore["Service"]["addMemory"] = Effect.fn("BotStore.addMemory")(
    function* (botId, text) {
      const id = BotMemoryNoteId.make(
        (yield* random.uuidV4().pipe(Effect.orDie)).replaceAll("-", "").slice(0, 12),
      );
      return yield* editNotes(botId, (notes, at) => {
        const note = { id, text: text.trim(), createdAt: at, updatedAt: at };
        return applied(botId, addMemoryNote(notes, note)).pipe(
          Effect.map((next) => ({ notes: next, result: note })),
        );
      });
    },
  );

  const updateMemory: BotStore["Service"]["updateMemory"] = Effect.fn("BotStore.updateMemory")(
    function* (botId, noteId, text) {
      return yield* editNotes(botId, (notes, at) =>
        applied(botId, updateMemoryNote(notes, noteId, text.trim(), at)).pipe(
          Effect.map((next) => ({
            notes: next,
            result: next.find((note) => note.id === noteId)!,
          })),
        ),
      );
    },
  );

  const deleteMemory: BotStore["Service"]["deleteMemory"] = Effect.fn("BotStore.deleteMemory")(
    function* (botId, noteId) {
      return yield* editNotes(botId, (notes) =>
        notes.some((note) => note.id === noteId)
          ? Effect.succeed({
              notes: notes.filter((note) => note.id !== noteId),
              result: notes.filter((note) => note.id !== noteId),
            })
          : Effect.fail(botError("No note has that id.", botId)),
      );
    },
  );

  const listSkills: BotStore["Service"]["listSkills"] = Effect.fn("BotStore.listSkills")(
    function* (botId) {
      const root = skillsFolderFor(botId);
      const names = yield* fileSystem
        .readDirectory(root)
        .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
      const rows = yield* sql<{ name: string; uses: number; last_used_at: string }>`
        SELECT name, uses, last_used_at FROM bot_skill_uses WHERE bot_id = ${botId}
      `.pipe(
        Effect.mapError((cause) => botError("Could not read the bot's skills.", botId, cause)),
      );
      const usesByName = new Map(rows.map((row) => [row.name, row]));
      const skills: Array<BotSkill> = [];
      for (const name of names.toSorted()) {
        if (!isBotSkillName(name)) continue;
        const skillPath = path.join(root, name, "SKILL.md");
        // A folder without a readable SKILL.md is not a skill yet, such as one being written.
        const contents = yield* fileSystem.readFileString(skillPath).pipe(Effect.option);
        if (contents._tag === "None") continue;
        const row = usesByName.get(name);
        skills.push({
          name,
          description: botSkillDescription(contents.value),
          path: skillPath,
          uses: row?.uses ?? 0,
          lastUsedAt: row?.last_used_at ?? null,
        });
      }
      return skills;
    },
  );

  // Fails naming the skills the bot does have, so it can retry with the right one.
  const missingSkill = (botId: BotId, name: BotSkillName) =>
    listSkills(botId).pipe(
      Effect.flatMap((skills) =>
        Effect.fail(
          botError(
            skills.length === 0
              ? `No skill is named "${name}"; you have none yet.`
              : `No skill is named "${name}". Yours: ${skills.map((skill) => skill.name).join(", ")}.`,
            botId,
          ),
        ),
      ),
    );

  const useSkill: BotStore["Service"]["useSkill"] = Effect.fn("BotStore.useSkill")(
    function* (botId, name) {
      const skillPath = path.join(skillsFolderFor(botId), name, "SKILL.md");
      const instructions = yield* fileSystem.readFileString(skillPath).pipe(Effect.option);
      if (instructions._tag === "None") return yield* missingSkill(botId, name);
      const at = yield* nowIso;
      const [row] = yield* sql<{ uses: number }>`
        INSERT INTO bot_skill_uses (bot_id, name, uses, last_used_at)
        VALUES (${botId}, ${name}, 1, ${at})
        ON CONFLICT (bot_id, name) DO UPDATE SET
          uses = uses + 1,
          last_used_at = excluded.last_used_at
        RETURNING uses
      `.pipe(
        Effect.mapError((cause) => botError("Could not count the skill's use.", botId, cause)),
      );
      return {
        instructions: instructions.value,
        folder: path.dirname(skillPath),
        dataFolder: skillDataFolderFor(botId, name),
        uses: row?.uses ?? 1,
      };
    },
  );

  const deleteSkill: BotStore["Service"]["deleteSkill"] = Effect.fn("BotStore.deleteSkill")(
    function* (botId, name) {
      // The count goes first, so a retry after a failed removal cannot bring an old count back.
      yield* sql`DELETE FROM bot_skill_uses WHERE bot_id = ${botId} AND name = ${name}`.pipe(
        Effect.mapError((cause) => botError("Could not delete the skill.", botId, cause)),
      );
      const folder = path.join(skillsFolderFor(botId), name);
      if (!(yield* fileSystem.exists(folder).pipe(Effect.orElseSucceed(() => false)))) {
        return yield* missingSkill(botId, name);
      }
      // A linked skill (`npx skills add` without --copy) loses only its link.
      yield* fileSystem
        .remove(folder, { recursive: true })
        .pipe(Effect.mapError((cause) => botError("Could not delete the skill.", botId, cause)));
      return yield* listSkills(botId);
    },
  );

  const startActivity: BotStore["Service"]["startActivity"] = Effect.fn("BotStore.startActivity")(
    function* (input) {
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const at = yield* nowIso;
      const since = yield* startOfLocalDay;
      return yield* sql
        .withTransaction(
          Effect.gen(function* () {
            // A paused bot's routine fires on; the same skip, with nothing run since, adds to
            // one row (a count and its first and last time) instead of a row per fire.
            if (input.skipped !== undefined) {
              const [repeated] = yield* sql<{ activity_id: string }>`
                UPDATE bot_activity SET skip_count = COALESCE(skip_count, 1) + 1, finished_at = ${at}
                WHERE activity_id = (
                  SELECT skip.activity_id FROM bot_activity AS skip
                  WHERE skip.bot_id = ${input.botId} AND skip.outcome = 'skipped'
                    AND skip.trigger = ${input.trigger} AND skip.reason IS ${input.skipped}
                    AND skip.scheduled_task_id IS ${input.scheduledTaskId ?? null}
                    AND skip.from_bot_id IS ${input.fromBotId ?? null}
                    AND skip.from_remote_bot IS ${input.fromRemoteBot?.name ?? null}
                    AND NOT EXISTS (
                      SELECT 1 FROM bot_activity AS later
                      WHERE later.bot_id = skip.bot_id AND later.outcome <> 'skipped'
                        AND later.started_at >= skip.started_at
                    )
                  ORDER BY skip.started_at DESC LIMIT 1
                )
                RETURNING activity_id
              `;
              if (repeated !== undefined) return repeated.activity_id;
            }
            const notice = input.notice ?? (yield* lastRunOfDay(input, since));
            yield* sql`
              INSERT INTO bot_activity (
                activity_id, bot_id, trigger, outcome, started_at, finished_at, reason,
                run_id, scheduled_task_id, from_bot_id, answer_to_bot_id, notice_json,
                from_remote_bot, from_remote_machine, source, about, uncounted, tag_thread_id
              ) VALUES (
                ${id}, ${input.botId}, ${input.trigger},
                ${input.skipped === undefined ? "running" : "skipped"}, ${at},
                ${input.skipped === undefined ? null : at}, ${input.skipped ?? null},
                ${input.runId}, ${input.scheduledTaskId ?? null}, ${input.fromBotId ?? null},
                ${input.answerToBotId ?? null}, ${notice === undefined ? null : encodeNotice(notice)},
                ${input.fromRemoteBot?.name ?? null}, ${input.fromRemoteBot?.machine ?? null},
                ${input.source ?? null}, ${input.about ?? null}, ${input.askedByUser ? 1 : null},
                ${input.tagThreadId ?? null}
              )
            `;
            // A tag's answer shows in the tagged thread; a delegated task's result is the bot's to read.
            const hidden =
              input.skipped !== undefined || input.runId === null
                ? null
                : input.trigger === "tag"
                  ? "whole"
                  : input.trigger === "task"
                    ? "prompt"
                    : null;
            if (hidden !== null) {
              yield* sql`
                INSERT OR IGNORE INTO bot_hidden_runs (bot_id, run_id, kind, at)
                VALUES (${input.botId}, ${input.runId}, ${hidden}, ${at})
              `;
            }
            yield* sql`
              DELETE FROM bot_activity WHERE bot_id = ${input.botId} AND activity_id NOT IN (
                SELECT activity_id FROM bot_activity WHERE bot_id = ${input.botId}
                ORDER BY started_at DESC LIMIT ${ACTIVITY_KEPT_PER_BOT}
              )
            `;
            return id;
          }),
        )
        .pipe(
          Effect.mapError((cause) => botError("Could not log the bot's run.", input.botId, cause)),
          Effect.tap(() =>
            input.trigger === "tag" || input.trigger === "task"
              ? PubSub.publish(hiddenRunChangesPubSub, input.botId).pipe(Effect.andThen(notify))
              : notify,
          ),
        );
    },
  );

  // The run that takes the daily cap's last slot, so the user hears the bot stops for the day.
  const lastRunOfDay = Effect.fnUntraced(function* (input: ActivityStart, since: string) {
    if (input.skipped !== undefined || input.runId === null || input.askedByUser) return undefined;
    const [row] = yield* sql<{ cap: number | null; count: number }>`
      SELECT bots.daily_run_cap AS cap, (
        SELECT COUNT(*) FROM bot_activity
        WHERE bot_id = ${input.botId} AND outcome NOT IN ('skipped', 'acted')
          AND uncounted IS NULL AND started_at >= ${since}
      ) AS count
      FROM bots WHERE bot_id = ${input.botId}
    `;
    return row?.cap != null && row.count + 1 === row.cap
      ? ({ _tag: "daily_limit" } satisfies BotRunNotice)
      : undefined;
  });

  const setNotice: BotStore["Service"]["setNotice"] = Effect.fn("BotStore.setNotice")(
    function* (botId, runId, notice) {
      const rows = yield* sql<{ activity_id: string }>`
        UPDATE bot_activity SET notice_json = ${encodeNotice(notice)}
        WHERE bot_id = ${botId} AND run_id = ${runId} AND outcome = 'running'
        RETURNING activity_id
      `.pipe(Effect.mapError((cause) => botError("Could not log the bot's run.", botId, cause)));
      if (rows.length > 0) yield* notify;
      return rows.length > 0;
    },
  );

  const isUnattendedRun: BotStore["Service"]["isUnattendedRun"] = Effect.fn(
    "BotStore.isUnattendedRun",
  )(function* (botId, runId) {
    const rows = yield* sql<{ activity_id: string }>`
      SELECT activity_id FROM bot_activity
      WHERE bot_id = ${botId} AND run_id = ${runId} AND outcome NOT IN ('skipped', 'acted')
      LIMIT 1
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the bot's activity.", botId, cause)),
    );
    return rows.length > 0;
  });

  const logAction: BotStore["Service"]["logAction"] = Effect.fn("BotStore.logAction")(
    function* (botId, text) {
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const at = yield* nowIso;
      yield* sql`
        INSERT INTO bot_activity (
          activity_id, bot_id, trigger, outcome, started_at, finished_at, reason
        ) VALUES (${id}, ${botId}, 'session', 'acted', ${at}, ${at}, ${text})
      `.pipe(Effect.mapError((cause) => botError("Could not log the bot's action.", botId, cause)));
      yield* notify;
    },
  );

  const finishActivity: BotStore["Service"]["finishActivity"] = Effect.fn(
    "BotStore.finishActivity",
  )(function* (input) {
    const at = input.finishedAt ?? (yield* nowIso);
    const failure = input.failure === undefined ? null : encodeFailure(input.failure);
    const quiet = yield* sql
      .withTransaction(
        Effect.gen(function* () {
          const finished = yield* sql<{ bot_id: BotId; run_id: string | null; started_at: string }>`
            UPDATE bot_activity SET
              outcome = ${input.outcome},
              finished_at = ${at},
              reason = COALESCE(${input.reason ?? null}, reason),
              -- A tag, a glance and another machine's request have nobody left to answer.
              failure_json = CASE
                WHEN trigger IN ('tag', 'glance') OR from_remote_bot IS NOT NULL
                THEN json_set(${failure}, '$.retryable', json('false'))
                ELSE ${failure} END
            WHERE activity_id = ${input.activityId} AND outcome = 'running'
            RETURNING bot_id, run_id, started_at
          `;
          const run = finished[0];
          if (input.outcome !== "stayed_quiet" || run === undefined || run.run_id === null)
            return null;
          yield* sql`
            INSERT OR IGNORE INTO bot_hidden_runs (bot_id, run_id, kind, at)
            VALUES (${run.bot_id}, ${run.run_id}, 'whole', ${run.started_at})
          `;
          return run.bot_id;
        }),
      )
      .pipe(Effect.mapError((cause) => botError("Could not log the bot's run.", undefined, cause)));
    if (quiet !== null) yield* PubSub.publish(hiddenRunChangesPubSub, quiet);
    yield* notify;
  });

  const noteMissedRoutine: BotStore["Service"]["noteMissedRoutine"] = Effect.fn(
    "BotStore.noteMissedRoutine",
  )(
    function* ({ botId, scheduledTaskId, title }) {
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const at = yield* nowIso;
      // A new id each time, so clients that heard of the last miss hear of this one.
      const runId = RunId.make(`${MISSED_RUN_PREFIX}${id}`);
      const failure = encodeFailure({ reason: "missed", message: "", retryable: true });
      yield* sql.withTransaction(
        Effect.gen(function* () {
          const moved = yield* sql<{ activity_id: string }>`
            UPDATE bot_activity SET run_id = ${runId}, finished_at = ${at}, about = ${title},
              skip_count = COALESCE(skip_count, 1) + 1
            WHERE activity_id = (
              SELECT miss.activity_id FROM bot_activity AS miss
              WHERE miss.bot_id = ${botId} AND miss.scheduled_task_id = ${scheduledTaskId}
                AND miss.run_id LIKE ${`${MISSED_RUN_PREFIX}%`} AND miss.retried IS NULL
                AND NOT EXISTS (
                  SELECT 1 FROM bot_activity AS later
                  WHERE later.bot_id = miss.bot_id AND later.outcome <> 'skipped'
                    AND later.scheduled_task_id = miss.scheduled_task_id
                    AND later.started_at > miss.started_at
                )
              ORDER BY miss.started_at DESC LIMIT 1
            )
            RETURNING activity_id
          `;
          if (moved.length > 0) return;
          yield* sql`
            INSERT INTO bot_activity (
              activity_id, bot_id, trigger, outcome, started_at, finished_at, run_id,
              scheduled_task_id, about, failure_json, uncounted
            ) VALUES (
              ${id}, ${botId}, 'routine', 'failed', ${at}, ${at}, ${runId}, ${scheduledTaskId},
              ${title}, ${failure}, 1
            )
          `;
        }),
      );
      yield* notify;
      yield* notifyNews(botId);
    },
    (effect, { botId }) =>
      effect.pipe(
        Effect.mapError((cause) => botError("Could not log the bot's run.", botId, cause)),
      ),
  );

  const claimRetry: BotStore["Service"]["claimRetry"] = Effect.fn("BotStore.claimRetry")(
    function* (botId, runId) {
      const [row] = yield* sql<
        ActivityRow & { readonly about: string | null; readonly source: string | null }
      >`
        UPDATE bot_activity SET retried = 1
        WHERE bot_id = ${botId} AND run_id = ${runId} AND outcome = 'failed' AND retried IS NULL
          AND json_extract(failure_json, '$.retryable') = 1
        RETURNING *
      `.pipe(Effect.mapError((cause) => botError("Could not log the bot's run.", botId, cause)));
      if (row === undefined || !isBotRunTrigger(row.trigger)) return null;
      yield* notify;
      return {
        activityId: row.activity_id,
        runId,
        trigger: row.trigger,
        scheduledTaskId: row.scheduled_task_id as ScheduledTaskId | null,
        about: row.about,
        source: row.source,
        fromBotId: row.from_bot_id as BotId | null,
        answerToBotId: row.answer_to_bot_id as BotId | null,
        startedAt: row.started_at,
      };
    },
  );

  const releaseRetry: BotStore["Service"]["releaseRetry"] = Effect.fn("BotStore.releaseRetry")(
    function* (activityId) {
      yield* sql`UPDATE bot_activity SET retried = NULL WHERE activity_id = ${activityId}`.pipe(
        Effect.mapError((cause) => botError("Could not log the bot's run.", undefined, cause)),
      );
      yield* notify;
    },
  );

  const saveBotError = (botId: BotId) => (cause: unknown) =>
    botError("Could not save the bot.", botId, cause);

  const setBotNotice: BotStore["Service"]["setBotNotice"] = Effect.fn("BotStore.setBotNotice")(
    function* (botId, notice) {
      const stored = encodeBotNoticeJson({ at: yield* nowIso, ...notice });
      yield* sql`UPDATE bots SET notice_json = ${stored} WHERE bot_id = ${botId}`.pipe(
        Effect.mapError(saveBotError(botId)),
      );
      yield* notify;
      yield* notifyNews(botId);
    },
  );

  const clearCardNotice: BotStore["Service"]["clearCardNotice"] = Effect.fn(
    "BotStore.clearCardNotice",
  )(function* (botId, cardId) {
    const cleared = yield* Effect.all([
      sql<{ bot_id: string }>`
        UPDATE bots SET notice_json = NULL
        WHERE bot_id = ${botId} AND json_extract(notice_json, '$.notice.cardId') = ${cardId}
        RETURNING bot_id
      `,
      sql<{ bot_id: string }>`
        UPDATE bot_activity SET notice_json = NULL
        WHERE bot_id = ${botId} AND json_extract(notice_json, '$.cardId') = ${cardId}
        RETURNING bot_id
      `,
    ]).pipe(Effect.mapError(saveBotError(botId)));
    if (cleared.flat().length > 0) yield* notify;
  });

  const setReplyChoices: BotStore["Service"]["setReplyChoices"] = Effect.fn(
    "BotStore.setReplyChoices",
  )(function* (botId, { runId, choices }) {
    const kept = [
      ...new Set(
        choices
          .map((choice) => choice.trim().slice(0, BOT_REPLY_CHOICE_MAX_LENGTH))
          .filter(Boolean),
      ),
    ].slice(0, BOT_REPLY_CHOICES_MAX);
    const stored = kept.length === 0 ? null : encodeReplyChoicesJson({ runId, choices: kept });
    yield* sql`UPDATE bots SET reply_choices_json = ${stored} WHERE bot_id = ${botId}`.pipe(
      Effect.mapError(saveBotError(botId)),
    );
    yield* notify;
  });

  const clearReplyChoices: BotStore["Service"]["clearReplyChoices"] = Effect.fn(
    "BotStore.clearReplyChoices",
  )(function* (botId, exceptRunId) {
    const cleared = yield* sql<{ bot_id: string }>`
      UPDATE bots SET reply_choices_json = NULL
      WHERE bot_id = ${botId} AND reply_choices_json IS NOT NULL
        AND json_extract(reply_choices_json, '$.runId') IS NOT ${exceptRunId ?? null}
      RETURNING bot_id
    `.pipe(Effect.mapError(saveBotError(botId)));
    if (cleared.length > 0) yield* notify;
  });

  const setLastReply: BotStore["Service"]["setLastReply"] = Effect.fn("BotStore.setLastReply")(
    function* (botId, reply) {
      yield* sql`
        UPDATE bots SET last_reply_json = ${encodeLastReplyJson(reply)} WHERE bot_id = ${botId}
      `.pipe(Effect.mapError(saveBotError(botId)));
    },
  );

  const listLastReplies: BotStore["Service"]["listLastReplies"] = Effect.fn(
    "BotStore.listLastReplies",
  )(
    function* () {
      const rows = yield* sql<{ bot_id: string; last_reply_json: string }>`
        SELECT bot_id, last_reply_json FROM bots WHERE last_reply_json IS NOT NULL
      `.pipe(NodeSqliteClient.readOnly);
      const replies = new Map<BotId, BotLastReply>();
      for (const row of rows) {
        const reply = decodeLastReplyJson(row.last_reply_json);
        if (Option.isSome(reply)) replies.set(row.bot_id as BotId, reply.value);
      }
      return replies;
    },
    Effect.mapError((cause) => botError("Could not list bots.", undefined, cause)),
  );

  const markQuiet: BotStore["Service"]["markQuiet"] = Effect.fn("BotStore.markQuiet")(
    function* (botId, runId, reason) {
      const rows = yield* sql<{ activity_id: string }>`
        UPDATE bot_activity SET reason = ${reason}
        WHERE bot_id = ${botId} AND run_id = ${runId} AND outcome = 'running'
        RETURNING activity_id
      `.pipe(Effect.mapError((cause) => botError("Could not log the bot's run.", botId, cause)));
      return rows.length > 0;
    },
  );

  const quietReason: BotStore["Service"]["quietReason"] = Effect.fn("BotStore.quietReason")(
    function* (activityId) {
      const [row] = yield* sql<{ reason: string | null }>`
        SELECT reason FROM bot_activity WHERE activity_id = ${activityId}
      `.pipe(
        NodeSqliteClient.readOnly,
        Effect.mapError((cause) => botError("Could not read the bot's run.", undefined, cause)),
      );
      return row?.reason ?? null;
    },
  );

  const addAnswerFiles: BotStore["Service"]["addAnswerFiles"] = Effect.fn(
    "BotStore.addAnswerFiles",
  )(
    function* (botId, runId, files) {
      const [row] = yield* sql<{ activity_id: string; answer_files_json: string | null }>`
        SELECT activity_id, answer_files_json FROM bot_activity
        WHERE bot_id = ${botId} AND run_id = ${runId} AND outcome = 'running'
          AND answer_to_bot_id IS NOT NULL
      `;
      if (row === undefined) return false;
      const merged = [...new Set([...readAnswerFiles(row.answer_files_json), ...files])];
      yield* sql`
        UPDATE bot_activity SET answer_files_json = ${yield* encodeAnswerFiles(merged)}
        WHERE activity_id = ${row.activity_id}
      `;
      return true;
    },
    (effect, botId) =>
      effect.pipe(
        Effect.mapError((cause) => botError("Could not save the answer's files.", botId, cause)),
      ),
  );

  const answerFiles: BotStore["Service"]["answerFiles"] = Effect.fn("BotStore.answerFiles")(
    function* (activityId) {
      const [row] = yield* sql<{ answer_files_json: string | null }>`
        SELECT answer_files_json FROM bot_activity WHERE activity_id = ${activityId}
      `.pipe(NodeSqliteClient.readOnly);
      return readAnswerFiles(row?.answer_files_json ?? null);
    },
    Effect.mapError((cause) => botError("Could not read the answer's files.", undefined, cause)),
  );

  const decodeActivityRow = (row: ActivityRow) =>
    decodeActivity({
      id: row.activity_id,
      trigger: row.trigger,
      outcome: row.outcome,
      startedAt: row.started_at,
      finishedAt: row.finished_at,
      reason: row.reason,
      runId: row.run_id,
      scheduledTaskId: row.scheduled_task_id,
      fromBotId: row.from_bot_id,
      ...(row.from_remote_bot === null || row.from_remote_machine === null
        ? {}
        : { fromRemoteBot: { name: row.from_remote_bot, machine: row.from_remote_machine } }),
      ...(row.skip_count === null ? {} : { skipCount: row.skip_count }),
    });

  const listActivity: BotStore["Service"]["listActivity"] = Effect.fn("BotStore.listActivity")(
    function* (botId, limit) {
      const rows = yield* sql<ActivityRow>`
        SELECT * FROM bot_activity WHERE bot_id = ${botId}
        ORDER BY started_at DESC LIMIT ${limit}
      `.pipe(NodeSqliteClient.readOnly);
      return yield* Effect.forEach(rows.filter(hasKnownTrigger), decodeActivityRow);
    },
    (effect, botId) =>
      effect.pipe(
        Effect.mapError((cause) => botError("Could not read the bot's activity.", botId, cause)),
      ),
  );

  const listRunningActivity: BotStore["Service"]["listRunningActivity"] = Effect.fn(
    "BotStore.listRunningActivity",
  )(
    function* () {
      const rows = yield* sql<ActivityRow>`
        SELECT * FROM bot_activity WHERE outcome = 'running'
      `.pipe(NodeSqliteClient.readOnly);
      return yield* Effect.forEach(rows.filter(hasKnownTrigger), (row) =>
        decodeActivityRow(row).pipe(
          Effect.map((entry) => ({
            ...entry,
            botId: row.bot_id as BotId,
            answerToBotId: row.answer_to_bot_id as BotId | null,
            tagThreadId: row.tag_thread_id as ThreadId | null,
          })),
        ),
      );
    },
    Effect.mapError((cause) => botError("Could not read bot activity.", undefined, cause)),
  );

  const countRunsToday: BotStore["Service"]["countRunsToday"] = Effect.fn(
    "BotStore.countRunsToday",
  )(function* (botId) {
    const since = yield* startOfLocalDay;
    const [row] = yield* sql<{ count: number }>`
      SELECT COUNT(*) AS count FROM bot_activity
      WHERE bot_id = ${botId} AND outcome NOT IN ('skipped', 'acted') AND uncounted IS NULL
        AND started_at >= ${since}
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the bot's activity.", botId, cause)),
    );
    return row?.count ?? 0;
  });

  const sessionError = (botId: BotId) => (cause: unknown) =>
    botError("Could not update the bot's sessions.", botId, cause);

  const recordSession: BotStore["Service"]["recordSession"] = Effect.fn("BotStore.recordSession")(
    function* (botId, session) {
      const at = yield* nowIso;
      const inserted = yield* sql<{ thread_id: string }>`
        INSERT INTO bot_sessions (bot_id, thread_id, project_id, title, started_at, watching)
        VALUES (${botId}, ${session.threadId}, ${session.projectId}, ${session.title}, ${at},
          ${session.watching ? 1 : 0})
        ON CONFLICT (bot_id, thread_id) DO NOTHING
        RETURNING thread_id
      `.pipe(Effect.mapError(sessionError(botId)));
      if (inserted.length > 0) yield* notify;
    },
  );

  const setWatching: BotStore["Service"]["setWatching"] = Effect.fn("BotStore.setWatching")(
    function* (botId, session, seenWakeKeys, goal) {
      const at = yield* nowIso;
      const keys = seenWakeKeys === null ? null : (encodeWakeKeys(seenWakeKeys) ?? "");
      yield* sql`
        INSERT INTO bot_sessions (
          bot_id, thread_id, project_id, title, started_at, watching, last_wake_key, goal,
          started_by_bot, environment_id, machine, touched_at
        )
        VALUES (${botId}, ${session.threadId}, ${session.projectId}, ${session.title}, ${at},
          ${session.watching ? 1 : 0}, ${keys}, ${goal ?? null}, ${session.startedByBot ? 1 : 0},
          ${session.environmentId ?? null}, ${session.machine ?? null}, ${at})
        ON CONFLICT (bot_id, thread_id) DO UPDATE SET
          watching = excluded.watching,
          ended_reason = NULL,
          touched_at = excluded.touched_at,
          started_by_bot = MAX(started_by_bot, excluded.started_by_bot),
          last_wake_key = COALESCE(excluded.last_wake_key, last_wake_key),
          goal = CASE WHEN ${goal === undefined ? 1 : 0} THEN goal ELSE excluded.goal END
      `.pipe(Effect.mapError(sessionError(botId)));
      yield* notify;
    },
  );

  const listWatches: BotStore["Service"]["listWatches"] = Effect.fn("BotStore.listWatches")(
    function* (which = "watching") {
      const rows = yield* (
        which === "watching"
          ? sql<SessionRow>`SELECT * FROM bot_sessions WHERE watching = 1`
          : sql<SessionRow>`SELECT * FROM bot_sessions WHERE watching = 0 AND ended_reason = 'bot'`
      ).pipe(NodeSqliteClient.readOnly);
      return rows.map((row) => ({
        botId: row.bot_id as BotId,
        threadId: row.thread_id as ThreadId,
        title: row.title,
        touchedAtMs: Date.parse(row.touched_at ?? row.started_at),
        recentWakeKeys: decodeWakeKeys(row.last_wake_key),
        goal: row.goal,
        followUps: followUpsOf(row),
        remote:
          row.environment_id === null
            ? null
            : { environmentId: row.environment_id as EnvironmentId, machine: row.machine ?? "" },
      }));
    },
    Effect.mapError((cause) => botError("Could not read the bots' sessions.", undefined, cause)),
  );

  const listEndedWatches: BotStore["Service"]["listEndedWatches"] = Effect.fn(
    "BotStore.listEndedWatches",
  )(
    function* () {
      const rows = yield* sql<SessionRow>`
        SELECT * FROM bot_sessions
        WHERE watching = 0 AND ended_reason IN ('idle', 'archived', 'settled', 'bot')
          AND environment_id IS NULL
      `.pipe(NodeSqliteClient.readOnly);
      return rows.map((row) => ({
        botId: row.bot_id as BotId,
        threadId: row.thread_id as ThreadId,
        reason: row.ended_reason as BotWatchEndReason,
        startedByBot: row.started_by_bot === 1,
      }));
    },
    Effect.mapError((cause) => botError("Could not read the bots' sessions.", undefined, cause)),
  );

  const getSession: BotStore["Service"]["getSession"] = Effect.fn("BotStore.getSession")(
    function* (botId, threadId) {
      const [row] = yield* sql<SessionRow>`
        SELECT * FROM bot_sessions WHERE bot_id = ${botId} AND thread_id = ${threadId}
      `.pipe(NodeSqliteClient.readOnly, Effect.mapError(sessionError(botId)));
      if (row === undefined) return null;
      const session = sessionOf(row, DateTime.toEpochMillis(yield* DateTime.now));
      return yield* decodeSession(session).pipe(Effect.mapError(sessionError(botId)));
    },
  );

  const endWatch: BotStore["Service"]["endWatch"] = Effect.fn("BotStore.endWatch")(
    function* (botId, threadId, reason) {
      const ended = yield* sql<{ thread_id: string }>`
        UPDATE bot_sessions SET watching = 0, ended_reason = ${reason}
        WHERE bot_id = ${botId} AND thread_id = ${threadId}
          AND (watching = 1 OR ended_reason = 'bot')
        RETURNING thread_id
      `.pipe(Effect.mapError(sessionError(botId)));
      if (ended.length > 0) yield* notify;
      return ended.length > 0;
    },
  );

  const reviveWatch: BotStore["Service"]["reviveWatch"] = Effect.fn("BotStore.reviveWatch")(
    function* (botId, threadId) {
      const at = yield* nowIso;
      const revived = yield* sql<{ thread_id: string }>`
        UPDATE bot_sessions SET watching = 1, ended_reason = NULL, touched_at = ${at}
        WHERE bot_id = ${botId} AND thread_id = ${threadId} AND watching = 0
          AND ended_reason IN ('idle', 'archived', 'settled', 'bot')
        RETURNING thread_id
      `.pipe(Effect.mapError(sessionError(botId)));
      if (revived.length > 0) yield* notify;
      return revived.length > 0;
    },
  );

  // No `notify`: nothing a client shows changes.
  const touchWatch: BotStore["Service"]["touchWatch"] = Effect.fn("BotStore.touchWatch")(
    function* (botId, threadId) {
      const at = yield* nowIso;
      yield* sql`
        UPDATE bot_sessions SET touched_at = ${at}
        WHERE bot_id = ${botId} AND thread_id = ${threadId} AND watching = 1
      `.pipe(Effect.mapError(sessionError(botId)));
    },
  );

  const setWakeKeys: BotStore["Service"]["setWakeKeys"] = Effect.fn("BotStore.setWakeKeys")(
    function* (botId, threadId, keys) {
      yield* sql`
        UPDATE bot_sessions SET last_wake_key = ${encodeWakeKeys(keys)}
        WHERE bot_id = ${botId} AND thread_id = ${threadId}
      `.pipe(Effect.mapError(sessionError(botId)));
    },
  );

  const setFollowUps: BotStore["Service"]["setFollowUps"] = Effect.fn("BotStore.setFollowUps")(
    function* (botId, threadId, followUps) {
      yield* sql`
        UPDATE bot_sessions
        SET follow_ups = ${followUps.count}, follow_ups_since_ms = ${followUps.sinceMs}
        WHERE bot_id = ${botId} AND thread_id = ${threadId}
      `.pipe(Effect.mapError(sessionError(botId)));
      yield* notify;
    },
  );

  const reactionChangesPubSub = yield* PubSub.sliding<ThreadId>(64);

  const setMessageReaction: BotStore["Service"]["setMessageReaction"] = Effect.fn(
    "BotStore.setMessageReaction",
  )(function* (change) {
    const at = yield* nowIso;
    const rows = yield* (
      change.on
        ? sql<{ emoji: string }>`
            INSERT INTO bot_message_reactions (
              bot_id, thread_id, message_id, emoji, by, excerpt, created_at
            ) VALUES (
              ${change.botId}, ${change.threadId}, ${change.messageId}, ${change.emoji},
              ${change.by}, ${change.excerpt}, ${at}
            )
            ON CONFLICT DO NOTHING
            RETURNING emoji
          `
        : sql<{ emoji: string }>`
            DELETE FROM bot_message_reactions
            WHERE thread_id = ${change.threadId} AND message_id = ${change.messageId}
              AND by = ${change.by} AND emoji = ${change.emoji}
            RETURNING emoji
          `
    ).pipe(
      Effect.mapError((cause) => botError("Could not save the reaction.", change.botId, cause)),
    );
    if (rows.length > 0) yield* PubSub.publish(reactionChangesPubSub, change.threadId);
    return rows.length > 0;
  });

  const listMessageReactions: BotStore["Service"]["listMessageReactions"] = Effect.fn(
    "BotStore.listMessageReactions",
  )(function* (threadId) {
    const rows = yield* sql<{
      message_id: MessageId;
      emoji: string;
      by: BotMessageReaction["by"];
      created_at: string;
    }>`
      SELECT message_id, emoji, by, created_at FROM (
        SELECT rowid AS seq, * FROM bot_message_reactions WHERE thread_id = ${threadId}
        ORDER BY created_at DESC, rowid DESC LIMIT ${MESSAGE_REACTIONS_LISTED_PER_THREAD}
      ) ORDER BY created_at ASC, seq ASC
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the reactions.", undefined, cause)),
    );
    return rows.map((row) => ({
      messageId: row.message_id,
      emoji: row.emoji,
      by: row.by,
      createdAt: row.created_at,
    }));
  });

  const recentUserReactions: BotStore["Service"]["recentUserReactions"] = Effect.fn(
    "BotStore.recentUserReactions",
  )(function* (botId, limit) {
    const since = DateTime.formatIso(DateTime.subtract(yield* DateTime.now, { hours: 24 }));
    return yield* sql<{ emoji: string; excerpt: string }>`
      SELECT emoji, excerpt FROM bot_message_reactions
      WHERE bot_id = ${botId} AND by = 'user' AND created_at >= ${since}
      ORDER BY created_at DESC, rowid DESC LIMIT ${limit}
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the reactions.", botId, cause)),
    );
  });

  const noteUpdateReaction: BotStore["Service"]["noteUpdateReaction"] = Effect.fn(
    "BotStore.noteUpdateReaction",
  )(function* (botId, runId, emoji, on) {
    yield* (
      on
        ? sql`UPDATE bot_activity SET user_reaction = ${emoji}
            WHERE bot_id = ${botId} AND run_id = ${runId} AND source IS NOT NULL`
        : sql`UPDATE bot_activity SET user_reaction = NULL
            WHERE bot_id = ${botId} AND run_id = ${runId} AND user_reaction = ${emoji}`
    ).pipe(Effect.mapError((cause) => botError("Could not record the reaction.", botId, cause)));
  });

  const noteUserReply: BotStore["Service"]["noteUserReply"] = Effect.fn("BotStore.noteUserReply")(
    function* (botId) {
      const now = yield* DateTime.now;
      const at = DateTime.formatIso(now);
      const since = DateTime.formatIso(
        DateTime.subtract(now, { milliseconds: UPDATE_REPLY_WINDOW_MS }),
      );
      yield* sql`
        UPDATE bot_activity SET user_replied_at = ${at}
        WHERE bot_id = ${botId} AND source IS NOT NULL AND user_replied_at IS NULL
          AND outcome IN ('replied', 'answered') AND finished_at >= ${since}
      `.pipe(Effect.mapError((cause) => botError("Could not record the reply.", botId, cause)));
    },
  );

  const recentSourceUpdates: BotStore["Service"]["recentSourceUpdates"] = Effect.fn(
    "BotStore.recentSourceUpdates",
  )(function* (botId, source, limit) {
    const rows = yield* sql<{
      finished_at: string;
      user_reaction: string | null;
      user_replied_at: string | null;
    }>`
      SELECT finished_at, user_reaction, user_replied_at FROM bot_activity
      WHERE bot_id = ${botId} AND source = ${source} AND outcome IN ('replied', 'answered')
        AND finished_at IS NOT NULL
      ORDER BY finished_at DESC LIMIT ${limit}
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the bot's runs.", botId, cause)),
    );
    return rows.map((row) => ({
      finishedAtMs: Date.parse(row.finished_at),
      reaction: row.user_reaction,
      replied: row.user_replied_at !== null,
    }));
  });

  const noteThanks: BotStore["Service"]["noteThanks"] = Effect.fn("BotStore.noteThanks")(
    function* (botId, messageId) {
      const at = yield* nowIso;
      const rows = yield* sql<{ message_id: string }>`
        INSERT INTO bot_thanks (message_id, bot_id, at) VALUES (${messageId}, ${botId}, ${at})
        ON CONFLICT DO NOTHING
        RETURNING message_id
      `.pipe(Effect.mapError((cause) => botError("Could not save the thanks.", botId, cause)));
      if (rows.length > 0) yield* notify;
    },
  );

  const okCardChangesPubSub = yield* PubSub.sliding<ThreadId>(64);
  const okCardError = (botId: BotId) => (cause: unknown) =>
    botError("Could not save the card.", botId, cause);
  const okCardChanged = (threadId: ThreadId) =>
    PubSub.publish(okCardChangesPubSub, threadId).pipe(Effect.andThen(notify));
  const requireOkCard = (botId: BotId, row: OkCardRow) =>
    Effect.fromOption(okCardOf(row)).pipe(
      Effect.mapError(() => botError("Could not read the card.", botId)),
    );

  const insertOkCard: BotStore["Service"]["insertOkCard"] = Effect.fn("BotStore.insertOkCard")(
    function* (input) {
      const cardId = `ok-${yield* random.uuidV4().pipe(Effect.orDie)}`;
      const at = yield* nowIso;
      const [row] = yield* sql<OkCardRow>`
        INSERT INTO bot_ok_cards (
          card_id, bot_id, thread_id, title, detail, link, routine_json, status, created_at
        ) VALUES (
          ${cardId}, ${input.botId}, ${input.threadId}, ${input.title}, ${input.detail ?? null},
          ${input.link ?? null},
          ${input.routine === undefined ? null : encodeOkRoutineJson(input.routine)},
          'pending', ${at}
        )
        RETURNING *
      `.pipe(Effect.mapError(okCardError(input.botId)));
      if (row === undefined) return yield* botError("Could not save the card.", input.botId);
      yield* okCardChanged(input.threadId);
      return yield* requireOkCard(input.botId, row);
    },
  );

  const answerOkCard: BotStore["Service"]["answerOkCard"] = Effect.fn("BotStore.answerOkCard")(
    function* (botId, cardId, status) {
      const at = yield* nowIso;
      const [row] = yield* sql<OkCardRow>`
        UPDATE bot_ok_cards SET status = ${status}, answered_at = ${at}
        WHERE card_id = ${cardId} AND bot_id = ${botId} AND status = 'pending'
        RETURNING *
      `.pipe(Effect.mapError(okCardError(botId)));
      if (row === undefined) return null;
      yield* okCardChanged(row.thread_id as ThreadId);
      return yield* requireOkCard(botId, row);
    },
  );

  const reopenOkCard: BotStore["Service"]["reopenOkCard"] = Effect.fn("BotStore.reopenOkCard")(
    function* (botId, cardId, from) {
      const rows = yield* sql<{ thread_id: ThreadId }>`
        UPDATE bot_ok_cards SET status = 'pending', answered_at = NULL
        WHERE card_id = ${cardId} AND bot_id = ${botId} AND status = ${from}
        RETURNING thread_id
      `.pipe(Effect.mapError(okCardError(botId)));
      for (const row of rows) yield* okCardChanged(row.thread_id);
      return rows.length > 0;
    },
  );

  const listOkCards: BotStore["Service"]["listOkCards"] = Effect.fn("BotStore.listOkCards")(
    function* (threadId) {
      const rows = yield* sql<OkCardRow>`
        SELECT * FROM (
          SELECT * FROM bot_ok_cards WHERE thread_id = ${threadId}
          ORDER BY created_at DESC LIMIT ${OK_CARDS_LISTED_PER_THREAD}
        ) ORDER BY created_at ASC
      `.pipe(
        NodeSqliteClient.readOnly,
        Effect.mapError((cause) => botError("Could not read the cards.", undefined, cause)),
      );
      return rows.flatMap((row) => Option.toArray(okCardOf(row)));
    },
  );

  const declinedOkTitles: BotStore["Service"]["declinedOkTitles"] = Effect.fn(
    "BotStore.declinedOkTitles",
  )(function* (botId, since) {
    const rows = yield* sql<{ title: string }>`
      SELECT title FROM bot_ok_cards
      WHERE bot_id = ${botId} AND status = 'declined' AND answered_at >= ${since}
      ORDER BY answered_at DESC
    `.pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError((cause) => botError("Could not read the cards.", botId, cause)),
    );
    return rows.map((row) => row.title);
  });

  const listMorningBriefs: BotStore["Service"]["listMorningBriefs"] = Effect.fn(
    "BotStore.listMorningBriefs",
  )(
    function* () {
      const rows = yield* sql<{
        bot_id: string;
        morning_brief_json: string;
        morning_brief_last_at: string | null;
        updated_at: string;
      }>`
        SELECT bot_id, morning_brief_json, morning_brief_last_at, updated_at FROM bots
        WHERE morning_brief_json IS NOT NULL AND paused = 0
      `.pipe(NodeSqliteClient.readOnly);
      return rows.flatMap((row) => {
        const brief = readMorningBrief(row.morning_brief_json);
        return brief === null
          ? []
          : [
              {
                botId: row.bot_id as BotId,
                brief,
                lastAtMs: Date.parse(row.morning_brief_last_at ?? row.updated_at),
              },
            ];
      });
    },
    Effect.mapError((cause) =>
      botError("Could not read the bots' morning briefs.", undefined, cause),
    ),
  );

  const markMorningBriefSent: BotStore["Service"]["markMorningBriefSent"] = Effect.fn(
    "BotStore.markMorningBriefSent",
  )(function* (botId, at) {
    yield* sql`UPDATE bots SET morning_brief_last_at = ${at} WHERE bot_id = ${botId}`.pipe(
      Effect.mapError((cause) => botError("Could not save the bot.", botId, cause)),
    );
  });

  const listQuietHours: BotStore["Service"]["listQuietHours"] = Effect.fn(
    "BotStore.listQuietHours",
  )(
    function* () {
      const rows = yield* sql<{
        bot_id: string;
        quiet_hours_json: string;
        quiet_hours_told_at: string | null;
        updated_at: string;
      }>`
        SELECT bot_id, quiet_hours_json, quiet_hours_told_at, updated_at FROM bots
        WHERE quiet_hours_json IS NOT NULL
      `.pipe(NodeSqliteClient.readOnly);
      return rows.flatMap((row) => {
        const quietHours = readQuietHours(row.quiet_hours_json);
        return quietHours === null
          ? []
          : [
              {
                botId: row.bot_id as BotId,
                quietHours,
                toldAtMs: Date.parse(row.quiet_hours_told_at ?? row.updated_at),
              },
            ];
      });
    },
    Effect.mapError((cause) => botError("Could not read the bots' quiet hours.", undefined, cause)),
  );

  const markQuietHoursTold: BotStore["Service"]["markQuietHoursTold"] = Effect.fn(
    "BotStore.markQuietHoursTold",
  )(function* (botId, at) {
    yield* sql`UPDATE bots SET quiet_hours_told_at = ${at} WHERE bot_id = ${botId}`.pipe(
      Effect.mapError(saveBotError(botId)),
    );
  });

  const untoldNotices: BotStore["Service"]["untoldNotices"] = Effect.fn("BotStore.untoldNotices")(
    function* (botId, keys) {
      const rows = yield* sql<{ notice_key: string }>`
        SELECT notice_key FROM bot_notices
        WHERE bot_id = ${botId} AND ${sql.in("notice_key", keys)}
      `.pipe(
        Effect.mapError((cause) => botError("Could not read what the bot noticed.", botId, cause)),
      );
      const told = new Set(rows.map((row) => row.notice_key));
      return keys.filter((key) => !told.has(key));
    },
  );

  const markNoticesTold: BotStore["Service"]["markNoticesTold"] = Effect.fn(
    "BotStore.markNoticesTold",
  )(function* (botId, keys) {
    const now = yield* DateTime.now;
    const at = DateTime.formatIso(now);
    // A month covers every key's own day or update time; older rows only grow the table.
    const expired = DateTime.formatIso(DateTime.subtract(now, { days: 30 }));
    yield* sql
      .withTransaction(
        Effect.gen(function* () {
          yield* sql`DELETE FROM bot_notices WHERE bot_id = ${botId} AND noticed_at < ${expired}`;
          for (const key of keys)
            yield* sql`
                INSERT INTO bot_notices (bot_id, notice_key, noticed_at)
                VALUES (${botId}, ${key}, ${at})
                ON CONFLICT DO NOTHING
              `;
        }),
      )
      .pipe(
        Effect.mapError((cause) => botError("Could not save what the bot noticed.", botId, cause)),
      );
  });

  const threadNotes = yield* makeThreadNotesStore;

  return BotStore.of({
    ...threadNotes,
    botsRoot,
    folderFor,
    artifactsFolderFor,
    list,
    get,
    findByThreadId,
    insert,
    update,
    setScreenWatch,
    remove,
    moveThread,
    changes: Stream.fromPubSub(changesPubSub),
    newsChanges: Stream.fromPubSub(newsPubSub),
    listIndex,
    listHiddenRuns,
    hiddenRunChanges: Stream.fromPubSub(hiddenRunChangesPubSub),
    listRunsSince,
    listMemory,
    addMemory,
    updateMemory,
    deleteMemory,
    listSkills,
    useSkill,
    deleteSkill,
    startActivity,
    isUnattendedRun,
    logAction,
    finishActivity,
    noteMissedRoutine,
    claimRetry,
    releaseRetry,
    setBotNotice,
    clearCardNotice,
    setReplyChoices,
    clearReplyChoices,
    setLastReply,
    listLastReplies,
    markQuiet,
    quietReason,
    setNotice,
    addAnswerFiles,
    answerFiles,
    listActivity,
    listRunningActivity,
    countRunsToday,
    recordSession,
    setWatching,
    listWatches,
    listEndedWatches,
    getSession,
    endWatch,
    reviveWatch,
    touchWatch,
    setWakeKeys,
    setFollowUps,
    setMessageReaction,
    listMessageReactions,
    recentUserReactions,
    noteUpdateReaction,
    noteUserReply,
    recentSourceUpdates,
    messageReactionChanges: Stream.fromPubSub(reactionChangesPubSub),
    noteThanks,
    insertOkCard,
    answerOkCard,
    reopenOkCard,
    listOkCards,
    declinedOkTitles,
    okCardChanges: Stream.fromPubSub(okCardChangesPubSub),
    listMorningBriefs,
    markMorningBriefSent,
    listQuietHours,
    markQuietHoursTold,
    untoldNotices,
    markNoticesTold,
  });
});

export const layer = Layer.effect(BotStore, make);
