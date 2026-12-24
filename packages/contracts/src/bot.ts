import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

import {
  BotId,
  BotMemoryNoteId,
  EnvironmentId,
  ForwardCompatibleArray,
  IsoDateTime,
  MessageId,
  NonNegativeInt,
  PositiveInt,
  ProjectId,
  RunId,
  RuntimeRequestId,
  ScheduledTaskId,
  ThreadId,
  TrimmedNonEmptyString,
  TrimmedString,
} from "./baseSchemas.ts";
import { BotPetId, BotPetStateId } from "./botPets.ts";
import { ChatAttachment } from "./chatAttachment.ts";
import { ModelSelection } from "./modelSelection.ts";

export const BOT_NAME_MAX_LENGTH = 48;
export const BOT_INSTRUCTIONS_MAX_LENGTH = 8_000;
export const BOT_ANTI_JOBS_MAX_LENGTH = 4_000;
export const BOT_MEMORY_NOTE_MAX_LENGTH = 500;
export const BOT_MEMORY_MAX_NOTES = 100;
export const BOT_DAILY_RUN_CAP_MAX = 1_000;
/** Recent unattended runs a bot summary carries, enough for an unread count and notifications. */
export const BOT_RECENT_RUNS_LIMIT = 30;
/** Hidden runs `bots.subscribeHiddenRuns` lists for a chat, newest first: more than a chat loads. */
export const BOT_HIDDEN_RUNS_LIMIT = 500;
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
  /** The user reacted to one of its messages with an emoji that may need an answer. */
  "reaction",
  /** Its morning brief, the night's handover. */
  "brief",
  /** The user tagged it in a session; its answer shows there, so its chat leaves the run out. */
  "tag",
  /** It looked at the user's screen while watching it. */
  "glance",
]);
export type BotRunTrigger = typeof BotRunTrigger.Type;

/** Talking styles a bot can take; the server words each for the model. */
export const BOT_VOICE_PRESETS = ["plain", "warm", "playful", "formal", "genz"] as const;
export const BotVoicePreset = Schema.Literals(BOT_VOICE_PRESETS);
export type BotVoicePreset = typeof BotVoicePreset.Type;
export const BOT_VOICE_CUSTOM_MAX_LENGTH = 300;

/** How the bot talks: a preset, the user's own words, or both (the words refine the preset). */
export const BotVoice = Schema.Struct({
  preset: Schema.optional(BotVoicePreset),
  custom: Schema.optional(Schema.String.check(Schema.isMaxLength(BOT_VOICE_CUSTOM_MAX_LENGTH))),
});
export type BotVoice = typeof BotVoice.Type;

/** Reasoning levels a bot may pick for itself, lowest first; the user's limit is one of them. */
export const BOT_REASONING_LEVELS = ["low", "medium", "high", "xhigh"] as const;
export const BotReasoningLevel = Schema.Literals(BOT_REASONING_LEVELS);
export type BotReasoningLevel = typeof BotReasoningLevel.Type;

const BotTimeOfDay = TrimmedNonEmptyString.check(Schema.isPattern(/^([01]\d|2[0-3]):[0-5]\d$/));

/** When the bot hands the night over each day: a local time in the user's IANA time zone. */
export const BotMorningBrief = Schema.Struct({
  time: BotTimeOfDay,
  timeZone: TrimmedNonEmptyString,
});
export type BotMorningBrief = typeof BotMorningBrief.Type;

/**
 * Hours in which only a request that needs the user notifies; what it says meanwhile waits in its
 * chat. `to` before `from` ends the next day.
 */
export const BotQuietHours = Schema.Struct({
  from: BotTimeOfDay,
  to: BotTimeOfDay,
  timeZone: TrimmedNonEmptyString,
});
export type BotQuietHours = typeof BotQuietHours.Type;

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
 * Which sessions wake the bot without being handed to it: none, or any on its machine that
 * finishes, fails, stops or needs input, batched into one wake.
 */
export const BotWatchAll = Schema.Literals(["off", "machine"]);
export type BotWatchAll = typeof BotWatchAll.Type;

/**
 * What a watched session waits on when it needs the user. `card` is also the bot's own "needs
 * your OK" card, with the bot's thread as the session.
 */
export const BotWaitingRequest = Schema.Literals(["approval", "question", "card"]);
export type BotWaitingRequest = typeof BotWaitingRequest.Type;

/**
 * Why an unattended run matters beyond what it said, so notifications can say so: a watched
 * session it could not answer for, a goal it saw met, or a limit that stops it.
 */
export const BotRunNotice = Schema.Union([
  Schema.TaggedStruct("needs_you", {
    threadId: ThreadId,
    title: Schema.String,
    request: BotWaitingRequest,
    /** What it asks, as the user reads it: the command, the question or the card's detail. */
    detail: Schema.optional(Schema.String),
    /** For `card`: the OK card `bots.answerOk` takes. */
    cardId: Schema.optional(TrimmedNonEmptyString),
    /** For `approval` and `question`: the request to answer in the session. */
    requestId: Schema.optional(RuntimeRequestId),
    /** A question with one answer to pick, when it has few and short ones. */
    choices: Schema.optional(Schema.Array(Schema.String)),
    /** The one question in the request, when `choices` or `freeText` can answer it. */
    questionId: Schema.optional(TrimmedNonEmptyString),
    /** With `questionId`: the question also takes an answer in the user's own words. */
    freeText: Schema.optional(Schema.Boolean),
    /** The linked machine the session is on. Absent for one on the bot's machine. */
    environmentId: Schema.optional(EnvironmentId),
  }),
  Schema.TaggedStruct("goal_met", { threadId: ThreadId, title: Schema.String }),
  /** Its last goal follow-up for the session today. */
  Schema.TaggedStruct("follow_up_limit", { threadId: ThreadId, title: Schema.String }),
  /** Its last unattended run today under `dailyRunCap`. */
  Schema.TaggedStruct("daily_limit", {}),
]);
export type BotRunNotice = typeof BotRunNotice.Type;

/** Why a run ended without an answer, for a client to word next to what the user can do. */
export const BotRunFailure = Schema.Struct({
  /** `missed`: a routine whose time passed while the machine was off. */
  reason: Schema.Literals(["usage_limit", "sign_in", "stopped", "missed", "provider"]),
  /** The provider's own words, cut short; empty when it gave none. */
  message: Schema.String,
  /** When a usage limit resets. */
  resetsAt: Schema.optional(IsoDateTime),
  /** What it was doing, such as a routine's or a session's title. */
  about: Schema.optional(Schema.String),
  /** `bots.retryRun` can run it again. */
  retryable: Schema.Boolean,
  /** The user stopped it, so there is nothing to tell them. */
  byUser: Schema.optional(Schema.Boolean),
});
export type BotRunFailure = typeof BotRunFailure.Type;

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
  notice: Schema.optional(BotRunNotice),
  /** Set with the outcome `failed`. Absent from older servers. */
  failure: Schema.optional(BotRunFailure),
  /** The bot here that asked for this run, whose thread gets its answer. */
  askedBy: Schema.optional(BotId),
});
export type BotRecentRun = typeof BotRecentRun.Type;

/**
 * News about the bot that no unattended run in `recentRuns` carries: a request made in a run the
 * user started, or (`waited`) that quiet hours ended with something in its chat for the user.
 */
export const BotNotice = Schema.Struct({
  at: IsoDateTime,
  /** The run the user started that asked. */
  runId: Schema.optional(RunId),
  notice: Schema.Union([BotRunNotice, Schema.TaggedStruct("waited", {})]),
});
export type BotNotice = typeof BotNotice.Type;

/** The kind of step a session's run takes now, as a bot's chat words its own work. */
export const BotSessionActivity = Schema.Literals([
  "exploring",
  "building",
  "running",
  "browsing",
  "thinking",
  "waiting",
]);
export type BotSessionActivity = typeof BotSessionActivity.Type;

/** A thread the bot started, which it can keep managing. */
export const BotSession = Schema.Struct({
  threadId: ThreadId,
  projectId: ProjectId,
  title: Schema.String,
  startedAt: IsoDateTime,
  /** Whether the bot is woken when it finishes, fails or needs input. */
  watching: Schema.Boolean,
  /** Why the server stopped watching it on its own; absent while watched or stopped by hand. */
  watchEnded: Schema.optional(Schema.Literals(["idle", "archived", "settled", "deleted"])),
  /** False for a thread someone else started that the bot only watches. */
  startedByBot: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(true))),
  /** Each time it stops, the bot checks it against this and follows up until it is met. */
  goal: Schema.NullOr(BotWatchGoal).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
  /** Goal follow-ups in the last day, up to `BOT_WATCH_DAILY_FOLLOW_UP_LIMIT`. */
  followUpsToday: NonNegativeInt.pipe(Schema.withDecodingDefault(Effect.succeed(0))),
  /** A session on a linked machine, watched over the link. Absent for one on the bot's machine. */
  environmentId: Schema.optional(EnvironmentId),
  /** That machine's name as the link names it. */
  machine: Schema.optional(Schema.String),
  /**
   * What its run is doing now; clients show it only while the thread works. Servers send it on
   * `bots.subscribeLive`; older ones send it here.
   */
  activity: Schema.optional(BotSessionActivity),
});
export type BotSession = typeof BotSession.Type;

/** Why a call to another bot failed; the client words it, and an unknown reason reads as generic. */
export type BotCallFailureReason = "not-found" | "unreachable" | "paused";

/** The bot's call to another bot, from sending until the answer comes back. Never persisted. */
export const BotCalling = Schema.Struct({
  name: Schema.String,
  /** Absent when it is not known, such as for a bot that was not found. */
  pet: Schema.optional(Schema.String),
  /** The linked machine the other bot is on. Absent for a bot on this one. */
  machine: Schema.optional(Schema.String),
  since: IsoDateTime,
  /** Calling: sent, not started there yet. Answering: the other bot is working on it. */
  phase: Schema.Literals(["calling", "answering", "failed"]),
  /** For a failed call, usually a `BotCallFailureReason`. */
  reason: Schema.optional(Schema.String),
});
export type BotCalling = typeof BotCalling.Type;

/**
 * The start of a bot's latest finished message in its own chat, as plain text, for notifications
 * and the pet's speech. Absent until it replies in this chat.
 */
export const BotLastReply = Schema.Struct({
  text: Schema.String,
  at: IsoDateTime,
  /**
   * What the reply answers: something the user said or showed through the desktop pet, a
   * message they typed in a chat, or nothing (the bot spoke up on its own, such as a routine
   * or a glance). Absent from servers older than it.
   */
  answers: Schema.optional(Schema.Literals(["pet", "chat", "self"])),
});
export type BotLastReply = typeof BotLastReply.Type;

export const BOT_REPLY_CHOICES_MAX = 3;
export const BOT_REPLY_CHOICE_MAX_LENGTH = 40;

/** Answers the bot offers to its latest message; gone once the user writes or it runs again. */
export const BotReplyChoices = Schema.Struct({
  /** The run whose message they answer. */
  runId: RunId,
  choices: Schema.Array(Schema.String),
});
export type BotReplyChoices = typeof BotReplyChoices.Type;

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
   * its memory and recent messages, so its cost does not grow with the bot's age. So does the
   * user's own message to a large chat after a long pause.
   */
  rememberWholeConversation: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(false))),
  watchAll: BotWatchAll.pipe(Schema.withDecodingDefault(Effect.succeed("off" as const))),
  /** How it talks. Null: as its instructions say. */
  voice: Schema.NullOr(BotVoice).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
  /** Null: no morning brief. */
  morningBrief: Schema.NullOr(BotMorningBrief).pipe(
    Schema.withDecodingDefault(Effect.succeed(null)),
  ),
  /** Null: none. */
  quietHours: Schema.NullOr(BotQuietHours).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
  /** The highest reasoning it may switch itself to; it starts each chat at the model's default. */
  reasoningLimit: BotReasoningLevel.pipe(
    Schema.withDecodingDefault(Effect.succeed("xhigh" as const)),
  ),
  createdAt: IsoDateTime,
  updatedAt: IsoDateTime,
  recentRuns: ForwardCompatibleArray(BotRecentRun),
  /** The latest; clients announce it once, when it changes. */
  notice: Schema.optional(BotNotice),
  /**
   * The approval or question its own chat waits on, as a notice says it of a session it watches.
   * Not news: clients announce a waiting chat from the chat itself. Absent from older servers.
   */
  asking: Schema.optional(BotNotice),
  /** Threads the bot started in this environment, newest first. Absent from older servers. */
  sessions: Schema.optional(ForwardCompatibleArray(BotSession)),
  /** The chat its last clear replaced; a client still showing it moves to `threadId`. */
  formerThreadId: Schema.optional(ThreadId),
  /** Servers send it on `bots.subscribeLive`; older ones send it here. */
  calling: Schema.optional(BotCalling),
  /** Times the user thanked it lately, by a thanks emoji or a thank-you message. */
  thanks: Schema.optional(NonNegativeInt),
  /** Its "needs your OK" cards still waiting on the user. Absent from older servers. */
  pendingOks: Schema.optional(NonNegativeInt),
  /** Unattended runs it took today, against `dailyRunCap`. Absent from older servers. */
  runsToday: Schema.optional(NonNegativeInt),
  replyChoices: Schema.optional(BotReplyChoices),
  /** Servers send it on `bots.subscribeLive`; older ones send it here. */
  lastReply: Schema.optional(BotLastReply),
  /** Present while the user has it watching their screen, from its desktop pet. */
  screenWatch: Schema.optional(Schema.Struct({ since: IsoDateTime })),
});
export type Bot = typeof Bot.Type;

export const BOT_OK_TITLE_MAX_LENGTH = 120;
export const BOT_OK_DETAIL_MAX_LENGTH = 400;

/**
 * A daily or weekly routine the bot offers to set up; approving its card makes it with no turn
 * of the bot.
 */
export const BotOkRoutine = Schema.Struct({
  prompt: TrimmedNonEmptyString,
  timeOfDay: TrimmedNonEmptyString.check(Schema.isPattern(/^([01]?\d|2[0-3]):[0-5]\d$/)),
  /** 0 is Sunday. Absent: every day. */
  weekdays: Schema.optional(
    Schema.Array(Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 6 }))),
  ),
});
export type BotOkRoutine = typeof BotOkRoutine.Type;

/**
 * An action the bot prepared and asks the user to approve with one tap. Answered once: "Do it"
 * wakes the bot to carry it out (or makes the offered routine), "Not now" only records it.
 */
export const BotOkCard = Schema.Struct({
  id: TrimmedNonEmptyString,
  botId: BotId,
  threadId: ThreadId,
  title: Schema.String,
  detail: Schema.optional(Schema.String),
  /** A thread or pull request the action is about. */
  link: Schema.optional(Schema.String),
  routine: Schema.optional(BotOkRoutine),
  status: Schema.Literals(["pending", "approved", "declined"]),
  createdAt: IsoDateTime,
  answeredAt: Schema.NullOr(IsoDateTime),
});
export type BotOkCard = typeof BotOkCard.Type;

export const BotOkCardsInput = Schema.Struct({ threadId: ThreadId });
export type BotOkCardsInput = typeof BotOkCardsInput.Type;

/** Every card in the bot's thread, oldest first; each emission replaces the last. */
export const BotOkCardsResult = Schema.Struct({ cards: ForwardCompatibleArray(BotOkCard) });
export type BotOkCardsResult = typeof BotOkCardsResult.Type;

export const BotAnswerOkInput = Schema.Struct({
  botId: BotId,
  cardId: TrimmedNonEmptyString,
  approve: Schema.Boolean,
});
export type BotAnswerOkInput = typeof BotAnswerOkInput.Type;

/** Puts a card the user declined back to waiting. */
export const BotUndoOkInput = Schema.Struct({ botId: BotId, cardId: TrimmedNonEmptyString });
export type BotUndoOkInput = typeof BotUndoOkInput.Type;

/** Runs a failed unattended run again: the same routine, wake or message. */
export const BotRetryRunInput = Schema.Struct({ botId: BotId, runId: RunId });
export type BotRetryRunInput = typeof BotRetryRunInput.Type;

export const BOT_TAG_TEXT_MAX_LENGTH = 8_000;

/** A bot in a thread it does not own, as that thread's server knows it. */
export const BotThreadGuest = Schema.Struct({
  name: Schema.String,
  /** Its pet's id; a custom pet from another machine may not draw here. */
  pet: Schema.String,
  /** The machine it lives on, as named there. Absent for a bot on the thread's machine. */
  machine: Schema.optional(Schema.String),
});
export type BotThreadGuest = typeof BotThreadGuest.Type;

/**
 * A note in a thread that is not its agent's: the user tagging one of their bots, or the bot's
 * answer. Its agent never reads it.
 */
export const BotThreadNote = Schema.Struct({
  id: TrimmedNonEmptyString,
  threadId: ThreadId,
  bot: BotThreadGuest,
  author: Schema.Literals(["user", "bot"]),
  text: Schema.String,
  /** A user's tag: waiting for the bot until it answers, fails or is long past. */
  status: Schema.optional(Schema.Literals(["waiting", "answered", "failed"])),
  createdAt: IsoDateTime,
});
export type BotThreadNote = typeof BotThreadNote.Type;

/**
 * A bot on a linked machine watching a thread here for the user. Its machine cannot reach this
 * one, so this server watches and tells the bot; the watch ends once a run here ends.
 */
export const BotThreadWatcher = Schema.Struct({
  id: TrimmedNonEmptyString,
  bot: BotThreadGuest,
  goal: Schema.NullOr(Schema.String),
  since: IsoDateTime,
});
export type BotThreadWatcher = typeof BotThreadWatcher.Type;

export const BotThreadNotesInput = Schema.Struct({ threadId: ThreadId });
export type BotThreadNotesInput = typeof BotThreadNotesInput.Type;

/** Every note in the thread, oldest first, and its linked watchers; each emission replaces the last. */
export const BotThreadNotesResult = Schema.Struct({
  notes: ForwardCompatibleArray(BotThreadNote),
  watchers: ForwardCompatibleArray(BotThreadWatcher),
});
export type BotThreadNotesResult = typeof BotThreadNotesResult.Type;

/**
 * Brings a bot into a thread with the user's words. Sent to the thread's server for a bot there
 * or on a machine it links to (`bot.environmentId`), or to the bot's own server for a thread on
 * a machine that one links to (`threadEnvironmentId`).
 */
export const BotTagInput = Schema.Struct({
  threadId: ThreadId,
  threadEnvironmentId: Schema.optional(EnvironmentId),
  bot: Schema.Struct({
    name: BotName,
    id: Schema.optional(BotId),
    /** The linked machine the bot is on, when it is not this server's. */
    environmentId: Schema.optional(EnvironmentId),
  }),
  text: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_TAG_TEXT_MAX_LENGTH)),
});
export type BotTagInput = typeof BotTagInput.Type;

export const BotTagResult = Schema.Struct({ noteId: TrimmedNonEmptyString });
export type BotTagResult = typeof BotTagResult.Type;

/** The bots on each machine this server links to, for tagging them in its threads. */
export const BotLinkedListResult = Schema.Struct({
  machines: ForwardCompatibleArray(
    Schema.Struct({
      environmentId: EnvironmentId,
      machine: Schema.String,
      bots: Schema.Array(
        Schema.Struct({
          id: BotId,
          name: Schema.String,
          pet: Schema.String,
          paused: Schema.Boolean,
        }),
      ),
    }),
  ),
});
export type BotLinkedListResult = typeof BotLinkedListResult.Type;

export const BotStopThreadWatcherInput = Schema.Struct({
  threadId: ThreadId,
  watcherId: TrimmedNonEmptyString,
});
export type BotStopThreadWatcherInput = typeof BotStopThreadWatcherInput.Type;

/** A bot playing one of its pet's states for a moment, after `bot_react`. Never persisted. */
export const BotReaction = Schema.Struct({ botId: BotId, stateId: BotPetStateId });
export type BotReaction = typeof BotReaction.Type;

export const BOT_MESSAGE_REACTION_EMOJI_MAX_LENGTH = 32;

/** An emoji on a message in a bot's own thread, from the bot or the user. */
export const BotMessageReaction = Schema.Struct({
  messageId: MessageId,
  emoji: Schema.String,
  by: Schema.Literals(["bot", "user"]),
  createdAt: IsoDateTime,
});
export type BotMessageReaction = typeof BotMessageReaction.Type;

export const BotMessageReactionsInput = Schema.Struct({ threadId: ThreadId });
export type BotMessageReactionsInput = typeof BotMessageReactionsInput.Type;

/** Every reaction in the thread, oldest first; each emission replaces the last. */
export const BotMessageReactionsResult = Schema.Struct({
  reactions: ForwardCompatibleArray(BotMessageReaction),
});
export type BotMessageReactionsResult = typeof BotMessageReactionsResult.Type;

/** Adds (`on`) or removes the user's emoji on a message in the bot's own thread. */
export const BotReactToMessageInput = Schema.Struct({
  botId: BotId,
  threadId: ThreadId,
  messageId: MessageId,
  emoji: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_MESSAGE_REACTION_EMOJI_MAX_LENGTH)),
  on: Schema.Boolean,
});
export type BotReactToMessageInput = typeof BotReactToMessageInput.Type;

export const BotListResult = Schema.Struct({
  bots: ForwardCompatibleArray(Bot),
});
export type BotListResult = typeof BotListResult.Type;

export const BotSubscribeInput = Schema.Struct({});
export type BotSubscribeInput = typeof BotSubscribeInput.Type;

/**
 * What bots are doing this moment, kept in memory and apart from `bots.subscribe` so a working
 * session does not resend every bot. Clients lay it over their bots; each emission replaces the
 * last.
 */
export const BotLiveResult = Schema.Struct({
  bots: ForwardCompatibleArray(
    Schema.Struct({
      botId: BotId,
      calling: Schema.optional(BotCalling),
      lastReply: Schema.optional(BotLastReply),
    }),
  ),
  /** What each working session's run does now, by its thread. */
  sessions: ForwardCompatibleArray(
    Schema.Struct({ threadId: ThreadId, activity: BotSessionActivity }),
  ),
});
export type BotLiveResult = typeof BotLiveResult.Type;

export const BotHiddenRunsInput = Schema.Struct({ threadId: ThreadId });
export type BotHiddenRunsInput = typeof BotHiddenRunsInput.Type;

/**
 * Runs a bot's chat leaves out, newest first, up to `BOT_HIDDEN_RUNS_LIMIT`; each emission
 * replaces the last.
 */
export const BotHiddenRunsResult = Schema.Struct({
  /** Runs that ended quiet, and tags, whose answer shows in the tagged thread. */
  whole: Schema.Array(RunId),
  /** Runs a delegated task's result started while nobody watched: only the reply shows. */
  prompts: Schema.Array(RunId),
});
export type BotHiddenRunsResult = typeof BotHiddenRunsResult.Type;

export const BotCreateInput = Schema.Struct({
  name: BotName,
  pet: BotPetId,
  instructions: BotInstructions,
  antiJobs: BotAntiJobs,
  modelSelection: ModelSelection,
  routineModelSelection: Schema.optional(Schema.NullOr(ModelSelection)),
  dailyRunCap: Schema.optional(Schema.NullOr(BotDailyRunCap)),
  voice: Schema.optional(Schema.NullOr(BotVoice)),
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
  watchAll: Schema.optional(BotWatchAll),
  /** Null clears it. */
  voice: Schema.optional(Schema.NullOr(BotVoice)),
  /** Null turns it off. */
  morningBrief: Schema.optional(Schema.NullOr(BotMorningBrief)),
  /** Null turns them off. */
  quietHours: Schema.optional(Schema.NullOr(BotQuietHours)),
  reasoningLimit: Schema.optional(BotReasoningLevel),
});
export type BotUpdateInput = typeof BotUpdateInput.Type;

export const BotSetPausedInput = Schema.Struct({
  botId: BotId,
  paused: Schema.Boolean,
});
export type BotSetPausedInput = typeof BotSetPausedInput.Type;

export const BotSetScreenWatchInput = Schema.Struct({
  botId: BotId,
  on: Schema.Boolean,
});
export type BotSetScreenWatchInput = typeof BotSetScreenWatchInput.Type;

export const BOT_SCREEN_GLANCE_APP_NAME_MAX_LENGTH = 200;
export const BOT_SCREEN_GLANCE_WINDOW_TITLE_MAX_LENGTH = 300;
export const BOT_SCREEN_GLANCE_WINDOW_TEXT_MAX_LENGTH = 6_000;

/** What the user's screen shows now, sent by their desktop while a bot watches it. */
export const BotScreenGlanceInput = Schema.Struct({
  botId: BotId,
  /** A picture of the window, persisted into the bot's thread first. */
  attachments: Schema.Array(ChatAttachment).check(Schema.isMaxLength(1)),
  appName: Schema.optional(
    TrimmedString.check(Schema.isMaxLength(BOT_SCREEN_GLANCE_APP_NAME_MAX_LENGTH)),
  ),
  windowTitle: Schema.optional(
    TrimmedString.check(Schema.isMaxLength(BOT_SCREEN_GLANCE_WINDOW_TITLE_MAX_LENGTH)),
  ),
  /** The window's text, read through accessibility. */
  windowText: Schema.optional(
    Schema.String.check(Schema.isMaxLength(BOT_SCREEN_GLANCE_WINDOW_TEXT_MAX_LENGTH)),
  ),
  trigger: Schema.Literal("change"),
});
export type BotScreenGlanceInput = typeof BotScreenGlanceInput.Type;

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

/**
 * Starts or stops waking the bot for any thread here, or on a linked machine with `environmentId`.
 * `goal` omitted keeps it; null or "" clears.
 */
export const BotWatchThreadInput = Schema.Struct({
  botId: BotId,
  threadId: ThreadId,
  environmentId: Schema.optional(EnvironmentId),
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

/** A skill's folder name in the bot's skills folder: one path segment. */
export const BotSkillName = TrimmedNonEmptyString.check(
  Schema.isMaxLength(64),
  Schema.isPattern(/^[A-Za-z0-9][A-Za-z0-9._-]*$/u),
);
export type BotSkillName = typeof BotSkillName.Type;

export const BotSkill = Schema.Struct({
  name: BotSkillName,
  /** From its SKILL.md; empty when it has none. */
  description: Schema.String,
  /** Its SKILL.md. */
  path: TrimmedNonEmptyString,
  uses: NonNegativeInt,
  lastUsedAt: Schema.NullOr(IsoDateTime),
});
export type BotSkill = typeof BotSkill.Type;

export const BotSkillsListInput = Schema.Struct({ botId: BotId });
export type BotSkillsListInput = typeof BotSkillsListInput.Type;

export const BotSkillsListResult = Schema.Struct({ skills: Schema.Array(BotSkill) });
export type BotSkillsListResult = typeof BotSkillsListResult.Type;

/** Removes the skill's folder; its data folder stays. */
export const BotSkillDeleteInput = Schema.Struct({ botId: BotId, name: BotSkillName });
export type BotSkillDeleteInput = typeof BotSkillDeleteInput.Type;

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
  /** The bot on a linked machine whose request or answer started this run. */
  fromRemoteBot: Schema.optional(Schema.Struct({ name: Schema.String, machine: Schema.String })),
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
 * asker as an answer; an answer asks for nothing, and the server refuses a message back from it.
 */
export const formatBotMessage = (
  kind: "request" | "answer",
  fromName: string,
  text: string,
  /** One line the receiver reads in the header, which clients hide. */
  note = "",
) =>
  kind === "request"
    ? `Request from the bot ${fromName}. Do it in this thread; your last reply in this run is sent back to ${fromName} as the answer.${note === "" ? "" : ` ${note}`}\n\n${text}`
    : `Answer from the bot ${fromName} to your request. It gets no reply: do not message ${fromName} from this run.\n\n${text}`;

/** The text of a message made by `formatBotMessage`, without its header. */
export const botMessageBody = (message: string) => message.replace(BOT_MESSAGE_HEADER, "");

/** Message ids of the prompts that wake a bot when a session it watches changes. */
export const BOT_SESSION_WAKE_MESSAGE_ID_PREFIX = "bot-session:";
/** The message id of a bot maker's opening brief, which clients hide: the model reads it. */
export const BOT_MAKER_MESSAGE_ID_PREFIX = "bot-maker:";
/** Wakes the bot with the user's reactions. Under the session prefix, so clients that hide wakes hide it. */
export const BOT_REACTION_WAKE_MESSAGE_ID_PREFIX = `${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}reaction:`;
/** Wakes the bot to do what the user approved on a card; hidden as a wake, the card shows it. */
export const BOT_OK_WAKE_MESSAGE_ID_PREFIX = `${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}ok:`;
/** Wakes the bot for a tag in another thread; hidden as a wake, its answer shows there. */
export const BOT_TAG_WAKE_MESSAGE_ID_PREFIX = `${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}tag:`;
/** Carries on the bot's request at the reasoning it just raised; hidden as a wake. */
export const BOT_REASONING_WAKE_MESSAGE_ID_PREFIX = `${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}reasoning:`;

export class BotError extends Schema.TaggedError<BotError>()("BotError", {
  message: Schema.String,
  botId: Schema.optional(BotId),
  cause: Schema.optional(Schema.Defect()),
}) {}
