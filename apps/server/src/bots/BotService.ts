import {
  type BotId,
  BotId as BotIdSchema,
  CommandId,
  EnvironmentId,
  MessageId,
  type ProjectId,
  type RunId,
  type ScheduledTaskId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import {
  BOT_MAKER_MESSAGE_ID_PREFIX,
  BOT_OK_WAKE_MESSAGE_ID_PREFIX,
  BOT_REACTION_WAKE_MESSAGE_ID_PREFIX,
  BOT_REASONING_WAKE_MESSAGE_ID_PREFIX,
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  BOT_TAG_WAKE_MESSAGE_ID_PREFIX,
  type Bot,
  type BotActivityListInput,
  type BotActivityListResult,
  type BotArtifactEntry,
  type BotArtifactsListResult,
  type BotSkillDeleteInput,
  type BotSkillName,
  type BotSkillsListInput,
  type BotSkillsListResult,
  type BotCalling,
  type BotCallFailureReason,
  type BotCreateInput,
  type BotDeleteInput,
  type BotDeleteResult,
  BotError,
  type BotHiddenRunsInput,
  type BotHiddenRunsResult,
  type BotLastReply,
  type BotListResult,
  BotLiveResult,
  type BotMemoryAddInput,
  type BotMemoryDeleteInput,
  type BotMemoryListResult,
  type BotMemoryNoteResult,
  type BotMemoryUpdateInput,
  type BotMessageReactionsInput,
  type BotMessageReactionsResult,
  type BotMutationResult,
  type BotAnswerOkInput,
  type BotRetryRunInput,
  type BotUndoOkInput,
  type BotOkCard,
  type BotOkCardsInput,
  type BotOkCardsResult,
  type BotOkRoutine,
  type BotReactToMessageInput,
  type BotReaction,
  type BotReasoningLevel,
  type BotRunNotice,
  type BotRunTrigger,
  type BotScreenGlanceInput,
  type BotSession,
  type BotSessionActivity,
  type BotSetPausedInput,
  type BotSetScreenWatchInput,
  type BotStopThreadWatcherInput,
  type BotStopWatchingInput,
  type BotThreadGuest,
  type BotThreadNotesInput,
  type BotThreadNotesResult,
  type BotUpdateInput,
  type BotVoice,
  type BotWatchThreadInput,
  formatBotMessage,
} from "@t3tools/contracts/bot";
import {
  type BotPetDeleteInput,
  BotPetInUseError,
  type BotPetNotFoundError,
  BotPetStorageError,
  botPetStates,
  BUILT_IN_BOT_PET_IDS,
  isBuiltInBotPetId,
} from "@t3tools/contracts/botPets";
import type {
  ChatAttachment,
  ChatFileAttachment,
  ChatImageAttachment,
} from "@t3tools/contracts/chatAttachment";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import {
  type OrchestrationV2Actor,
  type OrchestrationV2ConversationMessage,
  type OrchestrationV2CreationSource,
  type OrchestrationV2LinkedSender,
  type OrchestrationV2Run,
  type OrchestrationV2TurnItem,
  type OrchestrationV2ThreadShell,
  isListedThreadLineage,
  isOrchestrationV2WorkActive,
} from "@t3tools/contracts/orchestrationV2";
import type { OrchestratorMcpThreadReadResult } from "@t3tools/contracts/orchestratorMcp";
import type { ScheduledTask, ScheduledTaskUpsertSchedule } from "@t3tools/contracts/scheduledTask";
import { PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX } from "@t3tools/contracts/threadPullRequest";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Deferred from "effect/Deferred";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as PubSub from "effect/PubSub";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";
import * as Schedule from "effect/Schedule";
import type * as Scope from "effect/Scope";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as SubscriptionRef from "effect/SubscriptionRef";

import {
  SUBAGENT_RESULT_TURN_ITEM_TYPES,
  subagentResultForRun,
} from "@t3tools/provider-core/server/subagentProjection";
import { botChatActivity } from "@t3tools/shared/botChatActivity";
import {
  botReplyExcerpt,
  botRunNotification,
  inBotQuietHours,
} from "@t3tools/shared/botNotifications";
import { modelSelectionsEqual } from "@t3tools/shared/model";
import { commandIndicatesFailure } from "@t3tools/shared/toolOutput";

import { stageLocalFileAttachment } from "../assets/AttachmentUpload.ts";
import {
  parseThreadSegmentFromAttachmentId,
  resolveAttachmentPath,
  resolveAttachmentPathById,
  toSafeThreadAttachmentSegment,
} from "../attachmentStore.ts";
import * as ServerConfig from "../config.ts";
import * as Project from "../project/ProjectService.ts";
import * as DocumentText from "../provider/DocumentText.ts";
import * as ProviderRegistry from "../provider/ProviderRegistry.ts";
import * as ThreadLaunchService from "../orchestration-v2/ThreadLaunchService.ts";
import * as ThreadMessageIntake from "../orchestration-v2/ThreadMessageIntake.ts";
import * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import * as ManagedProjectFolders from "../project/ManagedProjectFolders.ts";
import * as ScheduledTaskService from "../scheduledTasks/ScheduledTaskService.ts";
import * as DueHint from "../scheduling/DueHint.ts";
import * as Scheduler from "../scheduling/Scheduler.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as SecretRequests from "../secrets/SecretRequests.ts";
import { botFileAccess } from "./botFiles.ts";
import {
  cappedReasoning,
  defaultReasoning,
  pickedReasoning,
  reasoningChoice,
  reasoningControl,
  reasoningRank,
  withReasoning,
} from "./botReasoning.ts";
import { BOT_PAIR_WINDOW_MS, botRequestRefusal } from "./botMessageLimits.ts";
import { engagementNote, updateSource } from "./botEngagement.ts";
import {
  askingNotice,
  makeBotRequests,
  pendingRequestText,
  pendingSecretWakeNote,
  withPendingRequest,
} from "./botRequests.ts";
import * as BotSecrets from "./BotSecrets.ts";
import * as BotStore from "./BotStore.ts";
import type { BotWatch, EndedWatch, RemoteBot } from "./BotStore.ts";
import { botMakerPrompt } from "./botMakerPrompt.ts";
import {
  endsLinkedWatch,
  linkedWatchWakeText,
  type TaggedThread,
  tagPrompt,
  threadExcerpt,
} from "./botTags.ts";
import {
  dueMorningBriefAt,
  isTimeZone,
  morningBriefSinceMs,
  morningBriefWakeText,
  nextMorningBriefAt,
  type NightEvent,
} from "./morningBrief.ts";
import {
  isSingleEmoji,
  REACTION_WAKE_BATCH_MS,
  reactionExcerpt,
  reactionWakesBot,
  reactionWakeText,
  saysThanks,
  type UserReaction,
} from "./botMessageReactions.ts";
import {
  OK_DECLINE_QUIET_HOURS,
  okApprovedWakeText,
  undoOkRefusal,
  wasDeclined,
} from "./botOkCards.ts";
import * as BotPets from "./pets/BotPets.ts";
import {
  addToWatchAllBatch,
  type BotSessionWake,
  botSentKey,
  botSessionWake,
  botSessionWakeText,
  freshWakes,
  goalWakeStep,
  isActionableWake,
  isRunEnd,
  isUserWritten,
  letGoStep,
  rememberWakeKeys,
  remoteSessionWakes,
  replyExcerpt,
  runStopper,
  sentToUserWake,
  sessionWakeNotice,
  userMessageWake,
  type WakeSession,
  remoteWatchEndReason,
  setAsideWake,
  type BotWatchEndReason,
  type WatchAllEntry,
  wakesWatchAll,
  watchAllWakeText,
  watchEndReason,
  watchEndText,
  watchRevives,
} from "./sessionWatch.ts";
import {
  type CommandFailure,
  failureSignatures,
  greenPullRequests,
  repeatedFailures,
  similarNewSessions,
  type WorkNotice,
  workNoticesText,
} from "./workNotices.ts";
import {
  answerStep,
  unattendedRunContext,
  unattendedRunRefusal,
  watchUnattendedRun,
} from "./unattendedRun.ts";
import { nextScreenWatch, screenGlanceStep, screenGlanceWakeText } from "./screenWatch.ts";

const ARTIFACT_LIST_LIMIT = 1_000;
const ARTIFACT_MAX_DEPTH = 8;
const BOT_MESSAGE_MAX_LENGTH = 8_000;
// As many as one agent send may carry.
const BOT_MESSAGE_MAX_FILES = 8;
// Long enough to notice in the sidebar, short enough that the status shows again soon.
const BOT_REACTION_DURATION = "3 seconds";
// Two reactions in a row (a beat and its answer) both play; a third this soon is skipped, so a
// chatty model cannot keep its pet bouncing. The model is told, without an error to retry.
const BOT_REACTION_WINDOW_MS = 20_000;
const BOT_REACTIONS_PER_WINDOW = 2;
const SEEN_MESSAGES_KEPT = 5_000;
const CARRIED_RUNS_KEPT = 20;
const RAISED_RUN_WAIT_MS = 6 * 60 * 60 * 1_000;
// Often enough to follow a session's steps, rare enough to keep bot-list pushes cheap.
const SESSION_ACTIVITY_PUBLISH_MS = 1_500;
const TERMINAL_RUN_STATUSES: ReadonlySet<string> = new Set([
  "completed",
  "failed",
  "interrupted",
  "cancelled",
]);
const STARTED_RUN_STATUSES: ReadonlySet<string> = new Set(["starting", "running", "waiting"]);
// Sessions that end a run within this window wake a bot together. It also lets a session that is
// sent back to work at once go by without a wake.
const WAKE_BATCH = "30 seconds";
// How often bots watching every session look for patterns across them, beyond failing commands.
const NOTICE_SWEEP = "30 minutes";
// How often watches here are checked for having gone idle.
const WATCH_SWEEP = "1 hour";
const WATCH_RETRY = "1 minute";
const BRIEF_RETRY_MS = 60_000;
// Finished sessions a bot watching every session hears of at its next wake, newest kept.
const WATCH_ALL_FINISHED_KEPT = 50;
// As many patterns as one wake lists.
const WATCH_ALL_NOTICES_KEPT = 5;
const FAILURES_KEPT = 1_000;
const isPullRequestWake = (message: OrchestrationV2ConversationMessage) =>
  message.role === "user" && message.id.startsWith(PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX);
// A bot's launch tool sends the opening prompt as it creates the thread.
const LAUNCH_MESSAGE_WINDOW_MS = 60_000;
// An answer is the receiving bot's whole reply; past this it is cut, with a note.
const BOT_ANSWER_MAX_LENGTH = 40_000;
// The longest an answer waits on work its request started; then it goes as it stands.
const BOT_ANSWER_HOLD_MAX = "2 hours";
// A call to another bot shows on the desktop pet until answered, at most this long.
const CALL_FORGET_MS = 10 * 60_000;
const CALL_FAILED_SHOWN_MS = 30_000;
/** About three lines of a notification card. */
const BOT_LAST_REPLY_MAX_LENGTH = 280;
// How long a linked machine's answer waits here to be collected.
const REMOTE_ANSWER_KEPT = "1 hour";
// A clear the bot asked for waits this long for its turn; then the deletion stops that turn.
const CLEAR_CHAT_WAIT_MS = 2 * 60 * 60 * 1000;

/** One bot, here by id or on a linked machine by machine and name, as a key. */
const peerKey = (bot: Bot | RemoteBot) =>
  "id" in bot ? bot.id : `${bot.machine}/${bot.name}`.toLowerCase();

/** How a bot message names its sender: a bot on a linked machine with that machine. */
const senderName = (from: Bot | RemoteBot) =>
  "id" in from ? from.name : `${from.name} (${from.machine})`;

/** A request from a bot on a linked machine, whose answer that machine collects. */
interface RemoteRequest {
  readonly id: string;
  /** The link session that sent it: only it may collect the answer. */
  readonly owner: string;
  readonly from: RemoteBot;
  readonly answer: Deferred.Deferred<RemoteBotAnswer>;
}

/** What a bot here answered a linked machine's bot, with its files staged here. */
export interface RemoteBotAnswer {
  readonly text: string;
  readonly attachments: ReadonlyArray<ChatAttachment>;
  /** For a tag: what the bot asked the tagged thread's machine to do there. */
  readonly tag?: {
    readonly failed: boolean;
    readonly send?: string;
    readonly watch?: { readonly goal: string | null };
  };
}

/**
 * Where a tagged bot's answer goes and how it acts in the tagged thread, which may be here, on a
 * machine this one links to, or on one that only links here.
 */
export interface BotTagTarget {
  /** Posts the answer, or with null only ends the tag's wait. */
  readonly reply: (
    text: string | null,
    outcome: "answered" | "failed",
  ) => Effect.Effect<void, BotError>;
  /** Tells the thread's agent, as a message from the bot. */
  readonly send: (text: string) => Effect.Effect<void, BotError>;
  readonly watch: (goal: string | null) => Effect.Effect<void, BotError>;
}

/** Another bot's request, from its first run until its answer goes back. */
interface AnswerTracker {
  readonly receiver: Bot;
  readonly asker: BotId | RemoteRequest;
  /** How many bot requests deep it is; a request its runs send goes one deeper. */
  readonly depth: number;
  readonly firstRunId: RunId;
  readonly startedAtMs: number;
  /** The first run and the follow-ups its work woke; delegates of any of them hold the answer. */
  readonly runIds: Set<RunId>;
  readonly openFollowUps: Set<RunId>;
  /** Their activity entries, whose answer files go with the answer. */
  readonly activityIds: Array<string>;
  /** The newest reply, sent marked partial when a later run adds nothing. */
  lastReply: string;
  /** Asked for by a run the user spoke to the asker's desktop pet: the answer wakes it the same way. */
  readonly spoken: boolean;
  firstEnded: boolean;
  held: boolean;
  done: boolean;
}
/** A thread on a linked machine a bot is to watch, as read there over the link. */
export interface RemoteSessionWatch {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
  readonly title: string;
  readonly projectId: ProjectId;
  readonly read: OrchestratorMcpThreadReadResult;
  /** The bot launched it there, so it lists as its own session. */
  readonly startedByBot?: boolean;
}

/** What a watched thread's event tells the check beyond its current state. */
type WatchSignal =
  | { readonly userMessage: OrchestrationV2ConversationMessage }
  | { readonly wake: BotSessionWake };

// A stop's reason is the only record of who asked for it; this many runs' stoppers are kept.
const STOPPERS_KEPT = 1_000;

export interface BotRoutineInput {
  readonly title: string;
  readonly prompt: string;
  readonly schedule: ScheduledTaskUpsertSchedule;
}

export interface BotOrigin {
  readonly createdBy: OrchestrationV2Actor;
  readonly creationSource: OrchestrationV2CreationSource;
}

const botError = (message: string, botId?: BotId, cause?: unknown) =>
  new BotError({
    message,
    ...(botId === undefined ? {} : { botId }),
    ...(cause === undefined ? {} : { cause }),
  });

/** Trimmed, and null when it says nothing. */
const normalizeVoice = (voice: BotVoice | null): BotVoice | null => {
  const custom = voice?.custom?.trim() ?? "";
  if (voice?.preset === undefined && custom === "") return null;
  return {
    ...(voice?.preset === undefined ? {} : { preset: voice.preset }),
    ...(custom === "" ? {} : { custom }),
  };
};

export class BotService extends Context.Service<
  BotService,
  {
    readonly list: () => Effect.Effect<BotListResult, BotError>;
    /** Pushes the list when a bot's record changes; one shared read serves every subscriber. */
    readonly subscribe: () => Stream.Stream<BotListResult, BotError>;
    /** What bots are doing this moment: calls, latest replies, their sessions' steps. */
    readonly subscribeLive: Stream.Stream<BotLiveResult>;
    readonly subscribeHiddenRuns: (
      input: BotHiddenRunsInput,
    ) => Stream.Stream<BotHiddenRunsResult, BotError>;
    readonly findByThreadId: (threadId: ThreadId) => Effect.Effect<Bot | null, BotError>;
    /** The bot named or with this id, matched case-insensitively by name. */
    readonly find: (nameOrId: string) => Effect.Effect<Bot | null, BotError>;
    readonly create: (
      input: BotCreateInput & {
        readonly routines?: ReadonlyArray<BotRoutineInput>;
        readonly origin: BotOrigin;
      },
    ) => Effect.Effect<
      BotMutationResult & { readonly routines: ReadonlyArray<ScheduledTask> },
      BotError
    >;
    readonly update: (input: BotUpdateInput) => Effect.Effect<BotMutationResult, BotError>;
    readonly setPaused: (input: BotSetPausedInput) => Effect.Effect<BotMutationResult, BotError>;
    /** Starts or stops the bot watching the user's screen; starting again keeps its start. */
    readonly setScreenWatch: (input: BotSetScreenWatchInput) => Effect.Effect<Bot, BotError>;
    /**
     * What the user's screen shows now, from their desktop. Wakes a watching bot to say something
     * only if it is useful; dropped when it is not watching or glanced just now.
     */
    readonly screenGlance: (input: BotScreenGlanceInput) => Effect.Effect<void, BotError>;
    readonly delete: (input: BotDeleteInput) => Effect.Effect<BotDeleteResult, BotError>;
    /**
     * Gives the bot a blank chat: a new thread, so no history, provider session or side context
     * carries over. Its settings, routines, memory and files stay; the old thread is deleted.
     * `afterCurrentTurn` (the bot asking from its own turn) clears once that turn ends.
     */
    readonly clearChat: (input: {
      readonly botId: BotId;
      readonly origin: BotOrigin;
      readonly afterCurrentTurn?: boolean;
    }) => Effect.Effect<BotMutationResult, BotError>;
    readonly listMemory: (input: {
      readonly botId: BotId;
    }) => Effect.Effect<BotMemoryListResult, BotError>;
    readonly addMemory: (input: BotMemoryAddInput) => Effect.Effect<BotMemoryNoteResult, BotError>;
    readonly updateMemory: (
      input: BotMemoryUpdateInput,
    ) => Effect.Effect<BotMemoryNoteResult, BotError>;
    readonly deleteMemory: (
      input: BotMemoryDeleteInput,
    ) => Effect.Effect<BotMemoryListResult, BotError>;
    readonly listArtifacts: (input: {
      readonly botId: BotId;
    }) => Effect.Effect<BotArtifactsListResult, BotError>;
    readonly listSkills: (
      input: BotSkillsListInput,
    ) => Effect.Effect<BotSkillsListResult, BotError>;
    /** The user's way out of a skill: its folder and count go, its data stays. */
    readonly deleteSkill: (
      input: BotSkillDeleteInput,
    ) => Effect.Effect<BotSkillsListResult, BotError>;
    /** For the bot itself: a skill's SKILL.md and folders; counts one use. */
    readonly useSkill: (input: {
      readonly botId: BotId;
      readonly name: BotSkillName;
    }) => Effect.Effect<
      {
        readonly instructions: string;
        readonly folder: string;
        readonly dataFolder: string;
        readonly uses: number;
      },
      BotError
    >;
    /**
     * For the bot itself: the reasoning its chat runs at, up to the user's limit. A level at or
     * under the model's default stays; one above it carries the user's request on for one turn.
     */
    readonly setReasoning: (input: {
      readonly botId: BotId;
      readonly level: BotReasoningLevel | "default";
    }) => Effect.Effect<
      { readonly level: string; readonly limit: BotReasoningLevel; readonly continuing: boolean },
      BotError
    >;
    readonly listActivity: (
      input: BotActivityListInput,
    ) => Effect.Effect<BotActivityListResult, BotError>;
    /**
     * Asks another bot to do something: it runs in that bot's thread and its reply comes back
     * to `from`'s thread as an answer.
     */
    readonly sendBotMessage: (input: {
      readonly from: Bot;
      readonly to: string;
      readonly text: string;
      /** Paths in the sender's folder or its thread's attachments. */
      readonly files?: ReadonlyArray<string>;
    }) => Effect.Effect<{ readonly bot: Bot }, BotError>;
    /**
     * How deep `from`'s request to a bot on a linked machine goes, for that machine to check;
     * refuses, and logs it, a request the limits here forbid.
     */
    readonly remoteRequestDepth: (input: {
      readonly from: Bot;
      readonly to: string;
      readonly machine: string | undefined;
    }) => Effect.Effect<number, BotError>;
    /** The files a bot may send, checked and with links resolved, for a send to another machine. */
    readonly resolveFiles: (input: {
      readonly bot: Bot;
      readonly files: ReadonlyArray<string>;
    }) => Effect.Effect<ReadonlyArray<{ readonly path: string; readonly name: string }>, BotError>;
    /**
     * A request from a bot on a linked machine, sent by the link session `owner`. The bot here
     * answers it as it would a local bot; `remoteAnswer` collects the answer.
     */
    readonly receiveRemoteMessage: (input: {
      readonly from: RemoteBot;
      readonly owner: string;
      readonly to: string;
      readonly text: string;
      readonly attachments: ReadonlyArray<ChatAttachment>;
      /** How many bot requests deep it goes; absent from machines older than this field. */
      readonly depth?: number | undefined;
    }) => Effect.Effect<{ readonly bot: Bot; readonly requestId: string }, BotError>;
    /** Waits up to `timeoutMs` for that request's answer; null while the bot still works. */
    readonly remoteAnswer: (input: {
      readonly requestId: string;
      readonly owner: string;
      readonly timeoutMs: number;
    }) => Effect.Effect<RemoteBotAnswer | null, BotError>;
    /**
     * Moves `botId`'s call to another bot along, for its desktop pet: a call to the same bot keeps
     * its start, a failed one shows briefly, and null clears it.
     */
    readonly updateCall: (
      botId: BotId,
      call: Omit<BotCalling, "since"> | null,
    ) => Effect.Effect<void>;
    /** Gives a bot here the answer a bot on a linked machine sent back. */
    readonly deliverRemoteAnswer: (input: {
      readonly to: BotId;
      readonly from: RemoteBot;
      readonly text: string;
      readonly attachments: ReadonlyArray<ChatAttachment>;
    }) => Effect.Effect<void, BotError>;
    /** Stages files the bot may send as pending uploads, for any send or launch here. */
    readonly attachFiles: (input: {
      readonly bot: Bot;
      readonly files: ReadonlyArray<string>;
    }) => Effect.Effect<ReadonlyArray<ChatImageAttachment | ChatFileAttachment>, BotError>;
    /** Adds files to the answer of the bot's running run that another bot asked for. */
    readonly addAnswerFiles: (input: {
      readonly bot: Bot;
      readonly files: ReadonlyArray<string>;
    }) => Effect.Effect<void, BotError>;
    /** Launches a No project thread whose agent interviews the user and makes the bot. */
    readonly startMaker: (input: {
      readonly modelSelection: Bot["modelSelection"];
    }) => Effect.Effect<{ readonly threadId: ThreadId }, BotError>;
    /** Logs that the bot whose thread is `botThreadId` stopped a session; others are ignored. */
    readonly logSessionStop: (input: {
      readonly botThreadId: ThreadId;
      readonly threadId: ThreadId;
    }) => Effect.Effect<void>;
    /** The bot whose thread is `botThreadId` read a session, so a watch of it is not idle yet. */
    readonly noteSessionRead: (input: {
      readonly botThreadId: ThreadId;
      readonly threadId: ThreadId;
    }) => Effect.Effect<void>;
    /** A thread the bot started or watches, however far down its list. */
    readonly session: (
      botId: BotId,
      threadId: ThreadId,
    ) => Effect.Effect<BotSession | null, BotError>;
    /** Copies the files attached in a session into the bot's artifacts folder. */
    readonly saveThreadFiles: (input: {
      readonly bot: Bot;
      readonly threadId: ThreadId;
      readonly names?: ReadonlyArray<string>;
    }) => Effect.Effect<ReadonlyArray<{ readonly name: string; readonly path: string }>, BotError>;
    /** Starts or stops waking `bot` when a thread finishes, fails or needs input. */
    readonly watchThread: (input: {
      readonly bot: Bot;
      readonly threadId: ThreadId;
      readonly watching: boolean;
      /** Undefined keeps the goal set before; null or blank clears it. */
      readonly goal?: string | null | undefined;
      /** A thread on a linked machine, as read there; `RemoteBots` follows it over the link. */
      readonly remote?: RemoteSessionWatch | undefined;
      /** Stopping for good because the user asked; otherwise the watch waits for new work. */
      readonly userAsked?: boolean | undefined;
    }) => Effect.Effect<Omit<BotSession, "goal" | "followUpsToday" | "startedByBot">, BotError>;
    /** Watches on linked machines' sessions, for `RemoteBots` to read there. */
    readonly remoteWatches: () => Effect.Effect<
      ReadonlyArray<{
        readonly bot: Bot;
        readonly threadId: ThreadId;
        readonly environmentId: EnvironmentId;
        readonly machine: string;
        /** A wake it held back can go through now, so read it even while its stream is open. */
        readonly retry: boolean;
      }>,
      BotError
    >;
    /** A watched session a linked machine no longer has; ends its watches. */
    readonly remoteSessionGone: (input: {
      readonly environmentId: EnvironmentId;
      readonly machine: string;
      readonly threadId: ThreadId;
    }) => Effect.Effect<void>;
    /** A watched session on a linked machine as just read there; wakes its bots for what changed. */
    readonly remoteSessionRead: (input: {
      readonly environmentId: EnvironmentId;
      readonly machine: string;
      readonly read: OrchestratorMcpThreadReadResult;
    }) => Effect.Effect<void>;
    /**
     * What a watched session on a linked machine just showed on its live stream, such as a
     * request it opened: wakes its bots for what is new. `seen` keys are remembered with it, so a
     * later read there does not wake them again for the same thing.
     */
    readonly remoteSessionWake: (input: {
      readonly environmentId: EnvironmentId;
      readonly machine: string;
      readonly threadId: ThreadId;
      readonly title: string;
      readonly wakes: ReadonlyArray<BotSessionWake>;
      readonly seen?: ReadonlyArray<string>;
      readonly note?: string;
    }) => Effect.Effect<void>;
    /** A bot's own follow-up in a session it watches on a linked machine, as `botSentKey` marks it. */
    readonly remoteBotSent: (input: {
      readonly environmentId: EnvironmentId;
      readonly threadId: ThreadId;
      readonly botThreadId: ThreadId;
      readonly messageId: MessageId;
    }) => Effect.Effect<void>;
    /** Logs an answer the bot gave a session it watches on a linked machine. */
    readonly logRemoteAnswer: (input: {
      readonly bot: Bot;
      readonly logged: string;
    }) => Effect.Effect<void, BotError>;
    /** A step in a watched session's run on a linked machine, or null once the run ends. */
    readonly remoteSessionStep: (
      threadId: ThreadId,
      item: OrchestrationV2TurnItem | null,
    ) => Effect.Effect<void>;
    /** A linked machine with watched sessions stopped answering; each bot watching there hears once. */
    readonly remoteContactLost: (input: {
      readonly environmentId: EnvironmentId;
      readonly machine: string;
      readonly reason: string;
    }) => Effect.Effect<void>;
    /** The user's way to start, stop or change a watch, with its goal. */
    readonly setWatch: (input: BotWatchThreadInput) => Effect.Effect<BotMutationResult, BotError>;
    /** The user's way out of a watch: the bot is no longer woken for that session. */
    readonly stopWatching: (
      input: BotStopWatchingInput,
    ) => Effect.Effect<BotMutationResult, BotError>;
    /** Plays one of the bot's pet states on its avatar for a moment; false when skipped. */
    readonly react: (input: {
      readonly bot: Bot;
      readonly stateId: string;
    }) => Effect.Effect<boolean, BotError>;
    readonly reactions: Stream.Stream<ReadonlyArray<BotReaction>>;
    /** The user's emoji on or off a message in the bot's own thread; may wake the bot. */
    readonly reactToMessage: (
      input: BotReactToMessageInput,
    ) => Effect.Effect<BotMessageReactionsResult, BotError>;
    /** The bot's emoji on a message in its own thread; by default the user's latest. */
    readonly botReactToMessage: (input: {
      readonly bot: Bot;
      readonly messageId?: MessageId;
      readonly emoji: string;
    }) => Effect.Effect<{ readonly messageId: MessageId }, BotError>;
    /** Every reaction in a bot thread, again after each change. */
    readonly subscribeMessageReactions: (
      input: BotMessageReactionsInput,
    ) => Stream.Stream<BotMessageReactionsResult, BotError>;
    /** Deletes a pet, refusing a custom pet that a bot still uses. */
    readonly deletePet: (
      input: BotPetDeleteInput,
    ) => Effect.Effect<void, BotPetInUseError | BotPetNotFoundError | BotPetStorageError>;
    /** Posts a "needs your OK" card in the bot's chat; refuses one the user just declined. */
    readonly askOk: (input: {
      readonly bot: Bot;
      readonly title: string;
      readonly detail?: string | undefined;
      readonly link?: string | undefined;
      readonly routine?: BotOkRoutine | undefined;
    }) => Effect.Effect<{ readonly cardId: string }, BotError>;
    /**
     * The user's one answer to a card. Approving wakes the bot to act, or makes the offered
     * routine with no turn; declining only records it, which the bot reads on its next turns.
     */
    readonly answerOk: (input: BotAnswerOkInput) => Effect.Effect<BotOkCardsResult, BotError>;
    readonly undoOk: (input: BotUndoOkInput) => Effect.Effect<BotOkCardsResult, BotError>;
    readonly retryRun: (input: BotRetryRunInput) => Effect.Effect<BotMutationResult, BotError>;
    /** Every card in a bot thread, again after each change. */
    readonly subscribeOkCards: (
      input: BotOkCardsInput,
    ) => Stream.Stream<BotOkCardsResult, BotError>;
    /** Marks the bot's running unattended run as quiet. */
    readonly stayQuiet: (input: {
      readonly bot: Bot;
      readonly reason: string;
    }) => Effect.Effect<void, BotError>;
    /** Offers short answers under the message of the bot's running run. */
    readonly offerChoices: (input: {
      readonly bot: Bot;
      readonly choices: ReadonlyArray<string>;
    }) => Effect.Effect<void, BotError>;
    /** Brings a bot here into a thread here with the user's words; its answer is posted there. */
    readonly tag: (input: {
      readonly threadId: ThreadId;
      readonly bot: string;
      readonly text: string;
    }) => Effect.Effect<{ readonly noteId: string }, BotError>;
    /** Wakes `bot` for a tag in a thread on another machine; `target` posts and acts there. */
    readonly wakeForTag: (input: {
      readonly bot: Bot;
      readonly thread: TaggedThread;
      readonly text: string;
      readonly target: BotTagTarget;
    }) => Effect.Effect<void, BotError>;
    /** The bot's answer to the tag its running turn is for, and what it does about it. */
    readonly replyInThread: (input: {
      readonly bot: Bot;
      readonly text: string;
      readonly send?: string | undefined;
      readonly watch?: boolean | undefined;
      readonly goal?: string | undefined;
    }) => Effect.Effect<void, BotError>;
    /**
     * A note in a thread here, from a bot here or on another machine. A bot's note, or null text,
     * ends its waiting tags there.
     */
    readonly postThreadNote: (input: {
      readonly threadId: ThreadId;
      readonly bot: BotThreadGuest;
      readonly author: "user" | "bot";
      readonly text: string | null;
      readonly outcome?: "answered" | "failed" | undefined;
    }) => Effect.Effect<{ readonly noteId: string | null }, BotError>;
    /** A thread's title and latest messages, for a bot on a machine that cannot read it. */
    readonly describeTaggedThread: (
      threadId: ThreadId,
    ) => Effect.Effect<{ readonly title: string; readonly excerpt: string }, BotError>;
    /** Puts a linked machine's bot's message in a thread here, for its agent. */
    readonly sendFromLinkedBot: (input: {
      readonly threadId: ThreadId;
      readonly text: string;
      readonly sender: OrchestrationV2LinkedSender;
    }) => Effect.Effect<void, BotError>;
    readonly subscribeThreadNotes: (
      input: BotThreadNotesInput,
    ) => Stream.Stream<BotThreadNotesResult, BotError>;
    /** Watches a thread here for a linked machine's bot, which hears through `linkedWakes`. */
    readonly watchForLinkedBot: (input: {
      readonly threadId: ThreadId;
      readonly environmentId: EnvironmentId;
      readonly bot: BotThreadGuest & { readonly machine: string };
      readonly goal: string | null;
    }) => Effect.Effect<void, BotError>;
    readonly stopThreadWatcher: (
      input: BotStopThreadWatcherInput,
    ) => Effect.Effect<BotThreadNotesResult, BotError>;
    /**
     * Each linked machine a wake was just queued for in `BotStore`'s linked deliveries, for
     * `RemoteBots` to deliver. Subscribed before it reads what is already queued, so none slips by.
     */
    readonly linkedWakes: Effect.Effect<PubSub.Subscription<EnvironmentId>, never, Scope.Scope>;
    /**
     * A session a linked machine watches for a bot here changed: wakes it in its chat. A wake `id`
     * already taken here is dropped, so a retry there wakes it once.
     */
    readonly receiveLinkedWake: (input: {
      readonly id?: string | undefined;
      readonly to: string;
      readonly machine: string;
      readonly text: string;
    }) => Effect.Effect<void, BotError>;
    /** A tag from a linked machine's thread for a bot here; `remoteAnswer` collects its answer. */
    readonly receiveRemoteTag: (input: {
      readonly owner: string;
      readonly to: string;
      readonly thread: TaggedThread;
      readonly text: string;
    }) => Effect.Effect<{ readonly bot: Bot; readonly requestId: string }, BotError>;
    /** Answers an approval or question a session the bot watches waits on, and logs it. */
    readonly answerRequest: ReturnType<typeof makeBotRequests>["answerRequest"];
    /** Fills a watched session's secret card with the bot's stored secrets, by name. */
    readonly giveSecret: ReturnType<typeof makeBotRequests>["giveSecret"];
    /** Answers a session's approval or question here for a linked machine's bot that watches it. */
    readonly answerInSession: ReturnType<typeof makeBotRequests>["answerInSession"];
    /** Fills a session's secret card here with values a linked machine's bot sent. */
    readonly fillSecretCard: ReturnType<typeof makeBotRequests>["fillSecretCard"];
    /** The bot's secrets a `bot_give_secret` names, read here to fill a card on a linked machine. */
    readonly readSecrets: ReturnType<typeof makeBotRequests>["readSecrets"];
  }
>()("t3/bots/BotService") {}

const sameLive = Schema.toEquivalence(BotLiveResult);

const make = Effect.gen(function* () {
  const store = yield* BotStore.BotStore;
  const secrets = yield* BotSecrets.BotSecrets;
  const threadLaunch = yield* ThreadLaunchService.ThreadLaunchService;
  const threads = yield* ThreadManagementService.ThreadManagementService;
  const managedFolders = yield* ManagedProjectFolders.ManagedProjectFolders;
  const scheduledTasks = yield* ScheduledTaskService.ScheduledTaskService;
  const pets = yield* BotPets.BotPets;
  const config = yield* ServerConfig.ServerConfig;
  const requests = makeBotRequests({
    store,
    threads,
    secrets,
    secretRequests: yield* SecretRequests.SecretRequests,
  });
  // Optional so a harness without projects still builds; the log then names the project by id.
  const projects = yield* Effect.serviceOption(Project.ProjectService);
  // Optional like `projects`; without it a bot cannot change its reasoning.
  const providerRegistry = yield* Effect.serviceOption(ProviderRegistry.ProviderRegistry);
  // Sends and file staging run with the services they need, captured once here.
  const intakeContext = yield* Effect.context<
    | ThreadManagementService.ThreadManagementService
    | ServerConfig.ServerConfig
    | FileSystem.FileSystem
    | Path.Path
    | SecureRandom.SecureRandom
    | DocumentText.DocumentText
  >();
  const reactionsRef = yield* SubscriptionRef.make<ReadonlyArray<BotReaction>>([]);
  const recentReactionMs = new Map<string, ReadonlyArray<number>>();
  const serverSettings = yield* ServerSettings.ServerSettingsService;
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const random = yield* SecureRandom.SecureRandom;
  const serviceScope = yield* Effect.scope;

  const requireEnabled = serverSettings.getSettings.pipe(
    Effect.orElseSucceed(() => null),
    Effect.flatMap((settings) =>
      settings?.botsEnabled === true
        ? Effect.void
        : Effect.fail(botError("Bots is off on this machine. Turn it on in Settings → Labs.")),
    ),
  );

  const requireBot = (botId: BotId) =>
    store.get(botId).pipe(
      Effect.filterOrFail(
        (bot): bot is Bot => bot !== null,
        () => botError("That bot no longer exists.", botId),
      ),
    );

  // The thread is the truth for the model a person picks mid-conversation, and for what it asks.
  const withThreadState = Effect.fnUntraced(
    function* (bot: Bot) {
      const shell = yield* threads.getThreadShell(bot.threadId);
      if (shell === null) return bot;
      const asking = yield* askingNotice(threads, bot, shell);
      return {
        ...bot,
        modelSelection: shell.modelSelection,
        ...(asking === undefined ? {} : { asking }),
      };
    },
    (effect, bot) => effect.pipe(Effect.orElseSucceed(() => bot)),
  );

  const requirePet = Effect.fn("BotService.requirePet")(function* (petId: string) {
    const listed = yield* pets.list.pipe(
      Effect.mapError((cause) => botError("Could not read the pets.", undefined, cause)),
    );
    if (botPetStates(listed, petId) !== null) return;
    const choices = [
      ...BUILT_IN_BOT_PET_IDS,
      ...listed.custom.map((pet) => `${pet.id} (${pet.label})`),
    ];
    return yield* botError(`There is no pet "${petId}". Pick one of: ${choices.join(", ")}.`);
  });

  const requireFreeName = Effect.fn("BotService.requireFreeName")(function* (
    name: string,
    exceptBotId?: BotId,
  ) {
    const wanted = name.trim().toLowerCase();
    const bots = yield* store.list();
    const taken = bots.find(
      (bot) => bot.id !== exceptBotId && bot.name.trim().toLowerCase() === wanted,
    );
    if (taken !== undefined) {
      return yield* botError(`A bot named "${taken.name}" already exists. Pick another name.`);
    }
  });

  // Bots live in the No project, which a T3 home inside a Git checkout cannot provide.
  const scratchProject = (botId?: BotId) =>
    managedFolders.ensureScratchProject.pipe(
      Effect.mapError((cause) =>
        cause._tag === "ScratchUnavailableError"
          ? botError(
              cause.repositoryRoot === undefined
                ? "Bots can't be made on this machine because it can't hold threads without a project."
                : `Bots can't be made on this machine because its T3 Code home (${cause.baseDir}) is inside the Git repository ${cause.repositoryRoot}. Move T3 Code's home out of that repository and restart T3 Code.`,
              botId,
              cause,
            )
          : botError("Could not prepare the folder for threads without a project.", botId, cause),
      ),
    );

  // Each bot's latest call to another bot. In memory, like the answer trackers: a restart
  // forgets the call along with the answer it waits for.
  const calls = new Map<BotId, BotCalling>();
  // Each bot's latest finished message, read from here: the shell rows carry no message text.
  const lastReplies = new Map(
    yield* store
      .listLastReplies()
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not read the bots' last replies", { cause }).pipe(
            Effect.as(new Map<BotId, BotLastReply>()),
          ),
        ),
      ),
  );
  // What each watched session's run does now, in memory: clients word it under the bot's message.
  const sessionActivity = new Map<ThreadId, BotSessionActivity>();
  const liveRef = yield* SubscriptionRef.make<BotLiveResult>({ bots: [], sessions: [] });
  const publishLive = Effect.gen(function* () {
    const next: BotLiveResult = {
      bots: [...new Set([...calls.keys(), ...lastReplies.keys()])].map((botId) => {
        const calling = calls.get(botId);
        const lastReply = lastReplies.get(botId);
        return {
          botId,
          ...(calling === undefined ? {} : { calling }),
          ...(lastReply === undefined ? {} : { lastReply }),
        };
      }),
      sessions: [...sessionActivity].map(([threadId, activity]) => ({ threadId, activity })),
    };
    if (!sameLive(yield* SubscriptionRef.get(liveRef), next))
      yield* SubscriptionRef.set(liveRef, next);
  });
  yield* publishLive;
  let activityPublishPending = false;

  // A busy session takes several steps a second; they coalesce into one push per window.
  const publishActivity = Effect.suspend(() => {
    if (activityPublishPending) return Effect.void;
    activityPublishPending = true;
    return Effect.sleep(SESSION_ACTIVITY_PUBLISH_MS).pipe(
      Effect.andThen(
        Effect.suspend(() => {
          activityPublishPending = false;
          return publishLive;
        }),
      ),
      Effect.forkIn(serviceScope),
      Effect.asVoid,
    );
  });

  const noteSessionStep = (threadId: ThreadId, item: OrchestrationV2TurnItem) => {
    if (item.runId === null) return Effect.void;
    const next = botChatActivity([{ item }], item.runId)?.kind;
    // A streaming reply wraps up the run; the step before it says more.
    if (next === undefined || sessionActivity.get(threadId) === next) return Effect.void;
    sessionActivity.set(threadId, next);
    return publishActivity;
  };

  const endSessionSteps = (threadId: ThreadId) =>
    sessionActivity.delete(threadId) ? publishActivity : Effect.void;

  const updateCall: BotService["Service"]["updateCall"] = Effect.fn("BotService.updateCall")(
    function* (botId, next) {
      const current = calls.get(botId);
      if (next === null) {
        if (current === undefined) return;
        calls.delete(botId);
      } else {
        const now = yield* DateTime.now;
        const nowMs = DateTime.toEpochMillis(now);
        const same =
          current !== undefined &&
          current.phase !== "failed" &&
          current.name.toLowerCase() === next.name.toLowerCase();
        const call = {
          ...next,
          since: same ? current.since : DateTime.formatIso(now),
        };
        calls.set(botId, call);
        const shownMs =
          next.phase === "failed"
            ? CALL_FAILED_SHOWN_MS
            : CALL_FORGET_MS - (nowMs - Date.parse(call.since));
        yield* Effect.sleep(shownMs).pipe(
          Effect.andThen(
            Effect.suspend(() =>
              calls.get(botId) === call ? updateCall(botId, null) : Effect.void,
            ),
          ),
          Effect.forkIn(serviceScope),
        );
      }
      yield* publishLive;
    },
  );

  // Runs that carry on a request at a raised reasoning answer whoever that request came from.
  const carriedRuns = new Map<RunId, "pet" | "chat">();

  /** Who a run in the bot's chat answers, by its opening message: the pet, a typed chat, or a wake. */
  const runAudience = Effect.fnUntraced(function* (threadId: ThreadId, runId: RunId) {
    const carried = carriedRuns.get(runId);
    if (carried !== undefined) return carried;
    const opening = yield* threads
      .getThreadRecords(threadId, ["messages"], {
        messageRoles: ["user"],
        messageRunIds: [runId],
      })
      .pipe(
        Effect.map((records) => records.messages[0]),
        Effect.orElseSucceed(() => undefined),
      );
    return opening === undefined || opening.createdBy !== "user"
      ? ("self" as const)
      : opening.context?.source === "desktop-pet"
        ? ("pet" as const)
        : ("chat" as const);
  });

  const noteReply = Effect.fn("BotService.noteReply")(function* (
    botId: BotId,
    message: OrchestrationV2ConversationMessage,
  ) {
    const text = botReplyExcerpt(message.text, BOT_LAST_REPLY_MAX_LENGTH);
    if (text === null) return;
    const last = lastReplies.get(botId);
    // The same message again. The same words in a later one are a new reply.
    if (last?.text === text && Date.parse(last.at) >= DateTime.toEpochMillis(message.createdAt))
      return;
    const answers =
      message.runId === null
        ? ("self" as const)
        : yield* runAudience(message.threadId, message.runId);
    const reply = { text, at: DateTime.formatIso(message.updatedAt), answers };
    lastReplies.set(botId, reply);
    yield* publishLive;
    yield* store.setLastReply(botId, reply).pipe(Effect.ignore({ log: true }));
  });

  /** Shows `botId`'s call as being answered once `from` starts on it. */
  const callAnswering = (botId: BotId, from: string) =>
    Effect.suspend(() => {
      const current = calls.get(botId);
      return current?.phase === "calling" && current.name.toLowerCase() === from.toLowerCase()
        ? updateCall(botId, { ...current, phase: "answering" })
        : Effect.void;
    });

  /** Ends `botId`'s call when `from` answers it. */
  const answerCall = (botId: BotId, from: string) =>
    Effect.suspend(() =>
      calls.get(botId)?.name.toLowerCase() === from.toLowerCase()
        ? updateCall(botId, null)
        : Effect.void,
    );

  const list: BotService["Service"]["list"] = Effect.fn("BotService.list")(function* () {
    return { bots: yield* Effect.forEach(yield* store.list(), withThreadState) };
  });

  // What changes a bot with no change in the store: midnight starts its count of today's runs
  // over, and its chat asks the user something or was answered.
  const outsideChanges = yield* PubSub.sliding<void>(1);
  // Store changes that leave every bot as it was (a logged action, a skip) push nothing.
  const sharedList = yield* Stream.concat(
    Stream.fromEffect(list()),
    Stream.merge(store.changes, Stream.fromPubSub(outsideChanges)).pipe(
      Stream.mapEffect(() => list()),
    ),
  ).pipe(
    Stream.map((result) => ({ result, json: JSON.stringify(result) })),
    Stream.changesWith((previous, next) => previous.json === next.json),
    Stream.map(({ result }) => result),
    Stream.share({ capacity: 1, strategy: "sliding", replay: 1 }),
  );
  const subscribe: BotService["Service"]["subscribe"] = () => sharedList;

  const find: BotService["Service"]["find"] = Effect.fn("BotService.find")(function* (nameOrId) {
    const wanted = nameOrId.trim().toLowerCase();
    const bots = yield* store.list();
    return (
      bots.find((bot) => bot.id === nameOrId.trim()) ??
      bots.find((bot) => bot.name.toLowerCase() === wanted) ??
      null
    );
  });

  // A settled thread can leave the shell snapshot; a bot's thread stays in view.
  const keepInView = (botId: BotId, threadId: ThreadId, commandId: string) =>
    threads
      .dispatch({
        type: "thread.auto-settle.set",
        commandId: CommandId.make(commandId),
        threadId,
        enabled: false,
      })
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not keep the bot's thread from settling", { botId, cause }),
        ),
      );

  const create: BotService["Service"]["create"] = Effect.fn("BotService.create")(function* (input) {
    yield* requireEnabled;
    yield* requirePet(input.pet);
    yield* requireFreeName(input.name);
    const botId = BotIdSchema.make(`bot-${yield* random.uuidV4().pipe(Effect.orDie)}`);
    const { projectId } = yield* scratchProject(botId);
    const folder = store.folderFor(botId);
    yield* fileSystem
      .makeDirectory(store.artifactsFolderFor(botId), { recursive: true })
      .pipe(
        Effect.mapError((cause) => botError("Could not create the bot's folder.", botId, cause)),
      );
    yield* fileSystem
      .writeFileString(path.join(folder, "memory.json"), "[]\n")
      .pipe(
        Effect.mapError((cause) => botError("Could not create the bot's memory.", botId, cause)),
      );
    // Full access: routines run with nobody there to approve a tool call.
    const launched = yield* threadLaunch
      .launch({
        commandId: CommandId.make(`bot-create:${botId}`),
        projectId,
        title: input.name,
        titleRenamed: true,
        modelSelection: input.modelSelection,
        runtimeMode: "full-access",
        interactionMode: "default",
        workspaceStrategy: { type: "existing_worktree", worktreePath: folder },
        createdBy: input.origin.createdBy,
        creationSource: input.origin.creationSource,
      })
      .pipe(
        Effect.mapError((cause) => botError("Could not start the bot's thread.", botId, cause)),
      );
    yield* keepInView(botId, launched.threadId, `bot-auto-settle:${botId}`);
    const bot = yield* store.insert({
      id: botId,
      name: input.name,
      pet: input.pet,
      instructions: input.instructions,
      antiJobs: input.antiJobs,
      threadId: launched.threadId,
      projectId,
      modelSelection: input.modelSelection,
      routineModelSelection: input.routineModelSelection ?? null,
      dailyRunCap: input.dailyRunCap ?? null,
      voice: normalizeVoice(input.voice ?? null),
    });
    const routines = yield* Effect.forEach(input.routines ?? [], (routine, index) =>
      scheduledTasks
        .upsert({
          commandId: CommandId.make(`bot-routine:${botId}:${index}`),
          title: routine.title,
          prompt: routine.prompt,
          enabled: true,
          schedule: routine.schedule,
          projectId,
          threadId: bot.threadId,
          threadMode: "continue",
          workspaceStrategy: { type: "root" },
          modelSelection: bot.modelSelection,
          runtimeMode: "full-access",
          interactionMode: "default",
          createdBy: input.origin.createdBy,
          creationSource: input.origin.creationSource,
        })
        .pipe(
          Effect.map((result) => result.task),
          Effect.mapError((cause) =>
            botError(
              `The bot was made, but its routine "${routine.title}" was not: ${cause.message}`,
              botId,
              cause,
            ),
          ),
        ),
    );
    return { bot, routines };
  });

  const update: BotService["Service"]["update"] = Effect.fn("BotService.update")(function* (input) {
    const current = yield* requireBot(input.botId);
    if (input.pet !== undefined && input.pet !== current.pet) yield* requirePet(input.pet);
    if (input.name !== undefined) yield* requireFreeName(input.name, current.id);
    for (const timeZone of [input.morningBrief?.timeZone, input.quietHours?.timeZone]) {
      if (timeZone !== undefined && !isTimeZone(timeZone))
        return yield* botError(`Unknown time zone "${timeZone}".`, current.id);
    }
    if (input.quietHours != null && input.quietHours.from === input.quietHours.to) {
      return yield* botError("Quiet hours need a start and an end that differ.", current.id);
    }
    // Saved only when they change, since saving starts over what they have told the user about.
    const quietHours =
      input.quietHours === undefined ||
      (input.quietHours?.from === current.quietHours?.from &&
        input.quietHours?.to === current.quietHours?.to &&
        input.quietHours?.timeZone === current.quietHours?.timeZone)
        ? undefined
        : input.quietHours;
    // Saved only when it changes, since saving starts its wait for the next brief time over.
    const morningBrief =
      input.morningBrief === undefined ||
      (input.morningBrief?.time === current.morningBrief?.time &&
        input.morningBrief?.timeZone === current.morningBrief?.timeZone)
        ? undefined
        : input.morningBrief;
    const bot = yield* store.update(input.botId, {
      ...(input.name === undefined ? {} : { name: input.name }),
      ...(input.pet === undefined ? {} : { pet: input.pet }),
      ...(input.instructions === undefined ? {} : { instructions: input.instructions }),
      ...(input.antiJobs === undefined ? {} : { antiJobs: input.antiJobs }),
      ...(input.routineModelSelection === undefined
        ? {}
        : { routineModelSelection: input.routineModelSelection }),
      ...(input.dailyRunCap === undefined ? {} : { dailyRunCap: input.dailyRunCap }),
      ...(input.muted === undefined ? {} : { muted: input.muted }),
      ...(input.rememberWholeConversation === undefined
        ? {}
        : { rememberWholeConversation: input.rememberWholeConversation }),
      ...(input.watchAll === undefined ? {} : { watchAll: input.watchAll }),
      ...(input.voice === undefined ? {} : { voice: normalizeVoice(input.voice) }),
      ...(morningBrief === undefined ? {} : { morningBrief }),
      ...(quietHours === undefined ? {} : { quietHours }),
      ...(input.reasoningLimit === undefined ? {} : { reasoningLimit: input.reasoningLimit }),
    });
    if (bot.reasoningLimit !== current.reasoningLimit) yield* holdReasoningUnderLimit(bot);
    if (input.name !== undefined && input.name !== current.name) {
      yield* threads
        .dispatch({
          type: "thread.metadata.update",
          commandId: CommandId.make(`bot-rename:${bot.id}:${bot.updatedAt}`),
          threadId: bot.threadId,
          title: input.name,
        })
        .pipe(
          Effect.catch((cause) =>
            Effect.logWarning("Could not rename the bot's thread", { botId: bot.id, cause }),
          ),
        );
    }
    return { bot: yield* withThreadState(bot) };
  });

  const setPaused: BotService["Service"]["setPaused"] = Effect.fn("BotService.setPaused")(
    function* (input) {
      yield* requireBot(input.botId);
      const bot = yield* store.update(input.botId, { paused: input.paused });
      return { bot: yield* withThreadState(bot) };
    },
  );

  const setScreenWatch: BotService["Service"]["setScreenWatch"] = Effect.fn(
    "BotService.setScreenWatch",
  )(function* (input) {
    const current = yield* requireBot(input.botId);
    const next = nextScreenWatch(
      current.screenWatch,
      input.on,
      DateTime.formatIso(yield* DateTime.now),
    );
    const bot =
      next?.since === current.screenWatch?.since
        ? current
        : yield* store.setScreenWatch(current.id, next?.since ?? null);
    return yield* withThreadState(bot);
  });

  const remove: BotService["Service"]["delete"] = Effect.fn("BotService.delete")(function* (input) {
    const bot = yield* requireBot(input.botId);
    yield* scheduledTasks
      .deleteForThread(bot.threadId)
      .pipe(
        Effect.mapError((cause) => botError("Could not delete the bot's routines.", bot.id, cause)),
      );
    yield* threads
      .dispatch({
        type: "thread.archive",
        commandId: CommandId.make(`bot-delete:${bot.id}`),
        threadId: bot.threadId,
      })
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not archive the bot's thread", { botId: bot.id, cause }),
        ),
      );
    yield* store.remove(bot.id);
    // Secrets go with the bot even when its folder stays.
    yield* secrets.removeAll(bot.id);
    if (input.deleteFiles) {
      yield* fileSystem
        .remove(store.folderFor(bot.id), { recursive: true })
        .pipe(
          Effect.mapError((cause) =>
            botError("The bot was deleted, but its folder could not be removed.", bot.id, cause),
          ),
        );
    }
    return { botId: bot.id };
  });

  /** Moves the bot onto a new thread, unless it already left `fromThreadId`. */
  const replaceThread = Effect.fn("BotService.replaceThread")(function* (
    botId: BotId,
    fromThreadId: ThreadId,
    origin: BotOrigin,
  ) {
    const bot = yield* withThreadState(yield* requireBot(botId));
    if (bot.threadId !== fromThreadId) return { bot };
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const launched = yield* threadLaunch
      .launch({
        commandId: CommandId.make(`bot-clear:${bot.id}:${id}`),
        projectId: bot.projectId,
        title: bot.name,
        titleRenamed: true,
        modelSelection: bot.modelSelection,
        runtimeMode: "full-access",
        interactionMode: "default",
        workspaceStrategy: { type: "existing_worktree", worktreePath: bot.folder },
        createdBy: origin.createdBy,
        creationSource: origin.creationSource,
      })
      .pipe(
        Effect.mapError((cause) => botError("Could not start the bot's new chat.", bot.id, cause)),
      );
    yield* keepInView(bot.id, launched.threadId, `bot-clear-auto-settle:${bot.id}:${id}`);
    // Routines move before the old thread goes: deleting it deletes the tasks still bound to it.
    const moveRoutines = (fromThreadId: ThreadId, toThreadId: ThreadId) =>
      scheduledTasks
        .moveTasksToThread({ fromThreadId, toThreadId })
        .pipe(
          Effect.mapError((cause) => botError("Could not move the bot's routines.", bot.id, cause)),
        );
    yield* moveRoutines(bot.threadId, launched.threadId);
    const moved = yield* store
      .moveThread(bot.id, launched.threadId)
      .pipe(
        Effect.tapError(() => moveRoutines(launched.threadId, bot.threadId).pipe(Effect.ignore)),
      );
    if (lastReplies.delete(bot.id)) yield* publishLive;
    yield* threads
      .dispatch({
        type: "thread.delete",
        commandId: CommandId.make(`bot-clear-delete:${bot.id}:${id}`),
        threadId: bot.threadId,
      })
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not delete the bot's old chat", { botId: bot.id, cause }),
        ),
      );
    return { bot: yield* withThreadState(moved) };
  });

  const clearChat: BotService["Service"]["clearChat"] = Effect.fn("BotService.clearChat")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      if (input.afterCurrentTurn !== true) {
        return yield* replaceThread(bot.id, bot.threadId, input.origin);
      }
      const shell = yield* threads
        .getThreadShell(bot.threadId)
        .pipe(Effect.mapError((cause) => botError("Could not read your thread.", bot.id, cause)));
      const runId = shell?.activeRunId ?? null;
      const turnEnds =
        runId === null
          ? Effect.void
          : threads
              .waitForThread({
                projectId: bot.projectId,
                threadId: bot.threadId,
                runId,
                timeoutMs: CLEAR_CHAT_WAIT_MS,
              })
              .pipe(Effect.ignore);
      // Not kept across a restart: the bot is told it clears when the turn ends, and can retry.
      yield* turnEnds.pipe(
        Effect.andThen(replaceThread(bot.id, bot.threadId, input.origin)),
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not clear the bot's chat", { botId: bot.id, cause }),
        ),
        Effect.forkIn(serviceScope),
      );
      return { bot };
    },
  );

  const listArtifacts: BotService["Service"]["listArtifacts"] = Effect.fn(
    "BotService.listArtifacts",
  )(function* (input) {
    yield* requireBot(input.botId);
    const root = store.artifactsFolderFor(input.botId);
    const entries: Array<BotArtifactEntry> = [];
    let truncated = false;
    // Per directory; the listing owns the span.
    const walk: (relative: string, depth: number) => Effect.Effect<void> = Effect.fnUntraced(
      function* (relative: string, depth: number) {
        const names = yield* fileSystem
          .readDirectory(relative === "" ? root : path.join(root, relative))
          .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
        for (const name of names.toSorted()) {
          if (entries.length >= ARTIFACT_LIST_LIMIT) {
            truncated = true;
            return;
          }
          const childRelative = relative === "" ? name : `${relative}/${name}`;
          const absolutePath = path.join(root, childRelative);
          const info = yield* fileSystem.stat(absolutePath).pipe(Effect.option);
          if (info._tag === "None") continue;
          const isDirectory = info.value.type === "Directory";
          if (!isDirectory && info.value.type !== "File") continue;
          entries.push({
            path: childRelative,
            absolutePath,
            kind: isDirectory ? "directory" : "file",
            sizeBytes: isDirectory ? 0 : Number(info.value.size),
            modifiedAt:
              info.value.mtime._tag === "Some" ? info.value.mtime.value.toISOString() : null,
          });
          if (isDirectory && depth < ARTIFACT_MAX_DEPTH) yield* walk(childRelative, depth + 1);
        }
      },
    );
    yield* walk("", 0);
    return { root, entries, truncated };
  });

  /**
   * Puts a message from `from` in `to`'s thread and follows the run it starts. A request from a
   * bot on a linked machine carries `remoteRequest`, which collects its answer.
   */
  const deliverToBot = Effect.fn("BotService.deliverToBot")(function* (input: {
    readonly kind: "request" | "answer";
    readonly from: Bot | RemoteBot;
    readonly remoteRequest?: RemoteRequest;
    readonly to: Bot;
    /** For a request, how deep it goes; for an answer, the depth of the asking run it resumes. */
    readonly depth: number;
    /** A request sent from a run that handles `to`'s answer. */
    readonly repliesToAnswer?: boolean;
    readonly text: string;
    readonly attachments: ReadonlyArray<ChatAttachment>;
    /** Started by a message the user spoke to a desktop pet, so replies stay short and spoken. */
    readonly spoken?: boolean;
  }) {
    const { from, to } = input;
    if (input.kind === "answer") yield* answerCall(to.id, from.name);
    const sender = "id" in from ? { fromBotId: from.id } : { fromRemoteBot: from };
    const pair = [peerKey(from), peerKey(to)].toSorted().join(" ");
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const pairRecent = (pairRequests.get(pair) ?? []).filter(
      (at) => nowMs - at < BOT_PAIR_WINDOW_MS,
    );
    // Every delivery starts a paid run nobody here asked for, so each respects the daily cap.
    const refusal =
      (input.kind === "request"
        ? botRequestRefusal({
            depth: input.depth,
            repliesToAnswer: input.repliesToAnswer === true,
            pairRequests: pairRecent.length,
          })
        : null) ?? (yield* unattendedRunRefusal(store, serverSettings, to));
    if (refusal !== null) {
      yield* store.startActivity({
        botId: to.id,
        trigger: "bot_message",
        runId: null,
        ...sender,
        skipped: refusal,
      });
      return yield* botError(`${to.name} did not get the message: ${refusal}`, to.id);
    }
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const source =
      input.kind === "request"
        ? updateSource("bot", "id" in from ? from.id : `${from.machine}/${from.name}`)
        : undefined;
    const engagement =
      source === undefined ? "" : yield* engagementNote(store, threads, to, source);
    const sent = yield* ThreadMessageIntake.sendToThread({
      projectId: to.projectId,
      commandId: CommandId.make(`bot-message:${id}`),
      threadId: to.threadId,
      messageId: MessageId.make(`bot-message:${id}`),
      ...("id" in from ? { senderThreadId: from.threadId } : {}),
      text: formatBotMessage(input.kind, senderName(from), input.text, engagement),
      attachments: input.attachments,
      ...(input.spoken === true && input.kind === "answer"
        ? { context: { version: 1 as const, records: [], source: "desktop-pet" as const } }
        : {}),
      mode: "queue",
      ...unattendedRunContext(to),
      ...(to.routineModelSelection === null ? {} : { modelSelection: to.routineModelSelection }),
      // From the sending bot's tool call: the receiver's timeline folds it as from that bot.
      createdBy: "agent",
      creationSource: "mcp",
    }).pipe(
      Effect.mapError((cause) =>
        botError(
          cause._tag === "AttachmentClaimError" ? cause.message : "Could not deliver the message.",
          to.id,
          cause,
        ),
      ),
      Effect.provideContext(intakeContext),
    );
    if (input.kind === "request") pairRequests.set(pair, [...pairRecent, nowMs]);
    messageRuns.set(sent.run.id, {
      kind: input.kind,
      peer: "id" in from ? from.id : from,
      depth: input.depth,
    });
    const activityId = yield* store.startActivity({
      botId: to.id,
      trigger: "bot_message",
      runId: sent.run.id,
      about: from.name,
      ...sender,
      ...(source === undefined ? {} : { source }),
      ...(input.kind === "request" && "id" in from ? { answerToBotId: from.id } : {}),
    });
    const asker = "id" in from ? from.id : input.remoteRequest;
    const tracker =
      input.kind === "request" && asker !== undefined
        ? yield* openAnswer(to, asker, sent.run.id, activityId, input.spoken === true, input.depth)
        : undefined;
    if (tracker !== undefined && "id" in from && STARTED_RUN_STATUSES.has(sent.run.status))
      yield* callAnswering(from.id, to.name);
    yield* watchUnattendedRun({
      store,
      threads,
      bot: to,
      activityId,
      runId: sent.run.id,
      ...(to.routineModelSelection === null
        ? {}
        : {
            routineModel: {
              used: to.routineModelSelection,
              previous: (yield* withThreadState(to)).modelSelection,
            },
          }),
      ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, false) }),
    }).pipe(
      Effect.ensuring(Effect.sync(() => messageRuns.delete(sent.run.id))),
      Effect.forkIn(serviceScope),
    );
  });

  /** A file the bot asked to send, checked to stay in what the bot may read, links resolved. */
  const resolveBotFile = Effect.fn("BotService.resolveBotFile")(function* (
    bot: Bot,
    requested: string,
  ) {
    const segment = toSafeThreadAttachmentSegment(bot.threadId) ?? "";
    const folder = path.resolve(bot.folder);
    const attachmentsDir = path.resolve(config.attachmentsDir);
    // An attachment id of the bot's own thread names its stored file.
    const byId =
      !/[\\/]/u.test(requested) && parseThreadSegmentFromAttachmentId(requested) === segment
        ? resolveAttachmentPathById({ attachmentsDir, attachmentId: requested })
        : null;
    const target = byId ?? path.resolve(folder, requested);
    const access = (file: string, root: string, attachments: string) =>
      botFileAccess({
        target: file,
        botFolder: root,
        attachmentsDir: attachments,
        botThreadSegment: segment,
        sep: path.sep,
      });
    const denied = botError(
      `${requested} is outside your folder (${bot.folder}) and your thread's attachments.`,
      bot.id,
    );
    if (access(target, folder, attachmentsDir) === null) return yield* denied;
    const real = yield* fileSystem
      .realPath(target)
      .pipe(Effect.mapError((cause) => botError(`${requested} was not found.`, bot.id, cause)));
    const realFolder = yield* fileSystem.realPath(folder).pipe(Effect.orElseSucceed(() => folder));
    const realAttachments = yield* fileSystem
      .realPath(attachmentsDir)
      .pipe(Effect.orElseSucceed(() => attachmentsDir));
    // Checked again after links resolve, so a link in the folder cannot reach outside it.
    const kind = access(real, realFolder, realAttachments);
    if (kind === null) return yield* denied;
    const id = path.basename(real).split(".")[0];
    const name =
      kind === "attachment"
        ? yield* threads.getThreadRecords(bot.threadId, ["messages"]).pipe(
            Effect.map(
              (records) =>
                records.messages
                  .flatMap((message) => message.attachments)
                  .find((attachment) => attachment.id === id)?.name,
            ),
            Effect.orElseSucceed(() => undefined),
          )
        : undefined;
    return { path: real, name: name ?? path.basename(real) };
  });

  const stageFiles = Effect.fn("BotService.stageFiles")(function* (
    bot: Bot,
    files: ReadonlyArray<string>,
  ) {
    if (files.length > BOT_MESSAGE_MAX_FILES)
      return yield* botError(`Send at most ${BOT_MESSAGE_MAX_FILES} files at once.`, bot.id);
    return yield* Effect.forEach(files, (file) =>
      resolveBotFile(bot, file).pipe(
        Effect.flatMap((resolved) =>
          stageLocalFileAttachment(resolved).pipe(
            Effect.mapError((error) => botError(error.message, bot.id, error)),
            Effect.provideContext(intakeContext),
          ),
        ),
      ),
    );
  });

  const attachFiles: BotService["Service"]["attachFiles"] = Effect.fn("BotService.attachFiles")(
    function* (input) {
      return yield* stageFiles(input.bot, input.files);
    },
  );

  const addAnswerFiles: BotService["Service"]["addAnswerFiles"] = Effect.fn(
    "BotService.addAnswerFiles",
  )(function* (input) {
    const resolved = yield* Effect.forEach(input.files, (file) => resolveBotFile(input.bot, file));
    const shell = yield* threads
      .getThreadShell(input.bot.threadId)
      .pipe(
        Effect.mapError((cause) => botError("Could not read your thread.", input.bot.id, cause)),
      );
    const added =
      shell?.activeRunId == null
        ? false
        : yield* store.addAnswerFiles(
            input.bot.id,
            shell.activeRunId,
            resolved.map((file) => file.path),
          );
    if (!added)
      return yield* botError(
        "Only a run another bot asked for has an answer to add files to. Use `bot_message` with `files` to send files yourself.",
        input.bot.id,
      );
  });

  // Requests this server's bots are answering, by their first run. Kept in memory: after a
  // restart a follow-up still running answers alone, and a held answer with none running is lost.
  const answerTrackers = new Map<RunId, AnswerTracker>();

  // Requests from bots on linked machines, by id, until their answer is collected. Kept in
  // memory like the trackers: after a restart here the asking machine hears the request is gone.
  const remoteRequests = new Map<string, RemoteRequest>();

  // Runs another bot's request or answer started, until they end, for the limits on the
  // requests they send. In memory: a run that outlives a restart sends as if nobody asked.
  const messageRuns = new Map<
    RunId,
    {
      readonly kind: "request" | "answer";
      readonly peer: BotId | RemoteBot;
      readonly depth: number;
    }
  >();

  // When each pair of bots (`peerKey`s, sorted) sent each other requests in the last window.
  const pairRequests = new Map<string, ReadonlyArray<number>>();

  /** What started `bot`'s running turn, if another bot's message or its request's work did. */
  const messageOrigin = Effect.fnUntraced(function* (bot: Bot) {
    const shell = yield* threads
      .getThreadShell(bot.threadId)
      .pipe(Effect.orElseSucceed(() => null));
    const runId = shell?.activeRunId;
    if (runId == null) return undefined;
    const started = messageRuns.get(runId);
    if (started !== undefined) return started;
    for (const tracker of answerTrackers.values()) {
      if (tracker.receiver.id !== bot.id || tracker.done || !tracker.runIds.has(runId)) continue;
      return {
        kind: "request" as const,
        peer: typeof tracker.asker === "string" ? tracker.asker : tracker.asker.from,
        depth: tracker.depth,
      };
    }
    return undefined;
  });

  const openAnswer = Effect.fnUntraced(function* (
    receiver: Bot,
    asker: BotId | RemoteRequest,
    runId: RunId,
    activityId: string,
    spoken: boolean,
    depth: number,
  ) {
    const tracker: AnswerTracker = {
      receiver,
      asker,
      depth,
      spoken,
      firstRunId: runId,
      startedAtMs: DateTime.toEpochMillis(yield* DateTime.now),
      runIds: new Set([runId]),
      openFollowUps: new Set(),
      activityIds: [activityId],
      lastReply: "",
      firstEnded: false,
      held: false,
      done: false,
    };
    answerTrackers.set(runId, tracker);
    return tracker;
  });

  const clipAnswer = (reply: string) =>
    reply.length > BOT_ANSWER_MAX_LENGTH
      ? `${reply.slice(0, BOT_ANSWER_MAX_LENGTH)}\n\n(The answer was cut here.)`
      : reply;

  // Untraced: it runs inside the answer's settling.
  const runReply = Effect.fnUntraced(function* (receiver: Bot, run: OrchestrationV2Run) {
    return yield* threads
      .getThreadRecords(receiver.threadId, ["messages", "turnItems", "providerTurns"], {
        messageRoles: ["assistant"],
        messageRunIds: [run.id],
        turnItemRunId: run.id,
        turnItemTypes: SUBAGENT_RESULT_TURN_ITEM_TYPES,
        providerTurnAttemptIds: run.activeAttemptId === null ? [] : [run.activeAttemptId],
      })
      .pipe(
        Effect.map((records) => subagentResultForRun(records, run).text.trim()),
        Effect.orElseSucceed(() => ""),
      );
  });

  /** Sends an answer, with the files the request's runs added to it, to the bot that asked. */
  const sendAnswer = Effect.fn("BotService.sendAnswer")(
    function* (tracker: AnswerTracker, text: string) {
      const asker =
        typeof tracker.asker === "string" ? yield* store.get(tracker.asker) : tracker.asker;
      if (asker === null) return;
      // A file that went missing or is too large must not cost the asker its answer.
      const staged = yield* Effect.forEach(tracker.activityIds, (id) => store.answerFiles(id)).pipe(
        Effect.flatMap((files) => stageFiles(tracker.receiver, files.flat())),
        Effect.map((attachments) => ({ attachments, note: "" })),
        Effect.catch((error) =>
          Effect.succeed({
            attachments: [],
            note: `\n\n(Its files could not be attached: ${error.message})`,
          }),
        ),
      );
      if ("answer" in asker) {
        yield* Deferred.succeed(asker.answer, {
          text: `${text}${staged.note}`,
          attachments: staged.attachments,
        });
        // The asking machine collects it within seconds unless it is asleep.
        yield* Effect.sleep(REMOTE_ANSWER_KEPT).pipe(
          Effect.andThen(Effect.sync(() => remoteRequests.delete(asker.id))),
          Effect.forkIn(serviceScope),
        );
        return;
      }
      yield* deliverToBot({
        kind: "answer",
        from: tracker.receiver,
        to: asker,
        depth: tracker.depth - 1,
        text: `${text}${staged.note}`,
        attachments: staged.attachments,
        spoken: tracker.spoken,
      });
    },
    (effect, tracker) =>
      effect.pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not send a bot's answer back", {
            botId: tracker.receiver.id,
            asker: typeof tracker.asker === "string" ? tracker.asker : tracker.asker.from,
            cause,
          }),
        ),
      ),
  );

  const partialAnswer = (tracker: AnswerTracker, why: string) =>
    tracker.lastReply === ""
      ? `${tracker.receiver.name} could not finish your request: ${why}.`
      : `${clipAnswer(tracker.lastReply)}\n\n(This answer may be incomplete: ${why}.)`;

  // Untraced: it runs inside the answer's settling.
  const answerWorkPending = Effect.fnUntraced(function* (tracker: AnswerTracker) {
    if (tracker.openFollowUps.size > 0) return true;
    // A session it started that just ended is about to wake it.
    for (const { sessionStartedAtMs } of endedSessions.get(tracker.receiver.id)?.values() ?? [])
      if (sessionStartedAtMs !== undefined && sessionStartedAtMs >= tracker.startedAtMs)
        return true;
    const delegates = yield* threads
      .getThreadRecords(tracker.receiver.threadId, ["turnItems"], {
        turnItemRunIds: [...tracker.runIds],
        turnItemTypes: ["subagent"],
      })
      .pipe(
        Effect.map((records) => records.turnItems),
        Effect.orElseSucceed(() => []),
      );
    if (delegates.some((item) => isOrchestrationV2WorkActive(item.status))) return true;
    const bot = yield* store.get(tracker.receiver.id).pipe(Effect.orElseSucceed(() => null));
    for (const session of bot?.sessions ?? []) {
      if (!session.watching || Date.parse(session.startedAt) < tracker.startedAtMs) continue;
      const shell = yield* threads
        .getThreadShell(session.threadId)
        .pipe(Effect.orElseSucceed(() => null));
      if (shell?.activeRunId != null) return true;
    }
    return false;
  });

  /** Called as each of the request's runs ends; sends the answer once nothing holds it. */
  const settleAnswer =
    (tracker: AnswerTracker, followUp: boolean) =>
    (result: {
      readonly run: OrchestrationV2Run | null;
      readonly quietReason: string | null;
    }): Effect.Effect<void> =>
      Effect.gen(function* () {
        const run = result.run;
        if (run !== null) tracker.openFollowUps.delete(run.id);
        const reply =
          run !== null && run.status === "completed" && result.quietReason === null
            ? yield* runReply(tracker.receiver, run)
            : "";
        if (reply !== "") tracker.lastReply = reply;
        if (!followUp) tracker.firstEnded = true;
        if (!tracker.firstEnded) return;
        const ended =
          run === null || run.status !== "completed"
            ? "failed"
            : reply === ""
              ? "quiet"
              : "replied";
        const step = answerStep({
          ended,
          followUp,
          workPending: yield* answerWorkPending(tracker),
        });
        if (step === "hold") {
          if (tracker.held) return;
          tracker.held = true;
          yield* Effect.sleep(BOT_ANSWER_HOLD_MAX).pipe(
            Effect.andThen(
              Effect.suspend(() =>
                finishAnswer(tracker, partialAnswer(tracker, "the work it started took too long")),
              ),
            ),
            Effect.forkIn(serviceScope),
          );
          return;
        }
        const text =
          step === "partial"
            ? partialAnswer(
                tracker,
                ended === "failed"
                  ? `its last run ended as ${run?.status ?? "unknown"}`
                  : "its last run had nothing to add",
              )
            : ended === "failed"
              ? `${tracker.receiver.name} could not finish your request: its run ended as ${run?.status ?? "unknown"}.`
              : reply !== ""
                ? clipAnswer(reply)
                : `${tracker.receiver.name} had nothing to report${result.quietReason === null ? "." : `: ${result.quietReason}`}`;
        yield* finishAnswer(tracker, text);
      });

  /** Sends the held answers of a bot that nothing will wake for them any more. */
  const settleHeldAnswers = Effect.fn("BotService.settleHeldAnswers")(function* (botId: BotId) {
    const refused = [...deferred].some((key) => key.startsWith(`${botId}:`));
    for (const tracker of answerTrackers.values()) {
      if (tracker.receiver.id !== botId || !tracker.held) continue;
      if (yield* answerWorkPending(tracker)) continue;
      yield* finishAnswer(
        tracker,
        refused || tracker.lastReply === ""
          ? partialAnswer(tracker, "it could not look at the work it started")
          : clipAnswer(tracker.lastReply),
      );
    }
  });

  // Checked and set with no yield between, so a hold's timeout and a run's end send one answer.
  const finishAnswer = (tracker: AnswerTracker, text: string) =>
    Effect.suspend(() => {
      if (tracker.done) return Effect.void;
      tracker.done = true;
      answerTrackers.delete(tracker.firstRunId);
      return sendAnswer(tracker, text);
    });

  /** The open request of `botId` a follow-up run belongs to, now counted among its runs. */
  const joinAnswer = (
    botId: BotId,
    runId: RunId,
    belongs: (tracker: AnswerTracker) => boolean,
  ): AnswerTracker | undefined => {
    for (const tracker of answerTrackers.values()) {
      if (tracker.receiver.id !== botId || tracker.done || !belongs(tracker)) continue;
      tracker.runIds.add(runId);
      tracker.openFollowUps.add(runId);
      return tracker;
    }
    return undefined;
  };

  /** Whether the bot's running turn answers a message the user spoke to its desktop pet. */
  const askedAloud = Effect.fnUntraced(function* (bot: Bot) {
    const shell = yield* threads
      .getThreadShell(bot.threadId)
      .pipe(Effect.orElseSucceed(() => null));
    if (shell?.activeRunId == null) return false;
    return yield* threads
      .getThreadRecords(bot.threadId, ["messages"], {
        messageRoles: ["user"],
        messageRunIds: [shell.activeRunId],
      })
      .pipe(
        Effect.map((records) =>
          records.messages.some((message) => message.context?.source === "desktop-pet"),
        ),
        Effect.orElseSucceed(() => false),
      );
  });

  const sendBotMessage: BotService["Service"]["sendBotMessage"] = Effect.fn(
    "BotService.sendBotMessage",
  )(function* (input) {
    yield* requireEnabled;
    const target = yield* find(input.to);
    if (target === null) return yield* botError("No bot on this machine has that name or id.");
    if (target.id === input.from.id) return yield* botError("A bot cannot message itself.");
    const text = input.text.trim();
    if (text.length === 0 || text.length > BOT_MESSAGE_MAX_LENGTH)
      return yield* botError(
        `A bot message needs between 1 and ${BOT_MESSAGE_MAX_LENGTH} characters.`,
        target.id,
      );
    const attachments = yield* stageFiles(input.from, input.files ?? []);
    const call = { name: target.name, pet: target.pet };
    yield* updateCall(input.from.id, { ...call, phase: "calling" });
    const origin = yield* messageOrigin(input.from);
    yield* deliverToBot({
      kind: "request",
      from: input.from,
      to: target,
      depth: (origin?.depth ?? 0) + 1,
      repliesToAnswer: origin?.kind === "answer" && origin.peer === target.id,
      text,
      attachments,
      spoken: yield* askedAloud(input.from),
    }).pipe(
      Effect.tapError(() =>
        updateCall(input.from.id, {
          ...call,
          phase: "failed",
          ...(target.paused ? { reason: "paused" satisfies BotCallFailureReason } : {}),
        }),
      ),
    );
    return { bot: target };
  });

  const remoteRequestDepth: BotService["Service"]["remoteRequestDepth"] = Effect.fn(
    "BotService.remoteRequestDepth",
  )(function* (input) {
    const origin = yield* messageOrigin(input.from);
    const depth = (origin?.depth ?? 0) + 1;
    const same = (left: string, right: string) => left.toLowerCase() === right.toLowerCase();
    const peer = origin?.kind === "answer" ? origin.peer : undefined;
    const refusal = botRequestRefusal({
      depth,
      // The asked bot's `machine` may be left out, so a bot of that name on any machine matches.
      repliesToAnswer:
        typeof peer === "object" &&
        same(peer.name, input.to) &&
        (input.machine === undefined || same(peer.machine, input.machine)),
      // The receiving machine counts the pair's requests.
      pairRequests: 0,
    });
    if (refusal === null) return depth;
    yield* store.startActivity({
      botId: input.from.id,
      trigger: "bot_message",
      runId: null,
      skipped: `Did not message ${input.to}: ${refusal}`,
    });
    return yield* botError(`${input.to} did not get the message: ${refusal}`, input.from.id);
  });

  const resolveFiles: BotService["Service"]["resolveFiles"] = Effect.fn("BotService.resolveFiles")(
    function* (input) {
      if (input.files.length > BOT_MESSAGE_MAX_FILES)
        return yield* botError(
          `Send at most ${BOT_MESSAGE_MAX_FILES} files at once.`,
          input.bot.id,
        );
      return yield* Effect.forEach(input.files, (file) => resolveBotFile(input.bot, file));
    },
  );

  const receiveRemoteMessage: BotService["Service"]["receiveRemoteMessage"] = Effect.fn(
    "BotService.receiveRemoteMessage",
  )(function* (input) {
    yield* requireEnabled;
    const target = yield* find(input.to);
    if (target === null) return yield* botError(`No bot on this machine is named ${input.to}.`);
    const text = input.text.trim();
    if (text.length === 0 || text.length > BOT_MESSAGE_MAX_LENGTH)
      return yield* botError(
        `A bot message needs between 1 and ${BOT_MESSAGE_MAX_LENGTH} characters.`,
        target.id,
      );
    const request: RemoteRequest = {
      id: yield* random.uuidV4().pipe(Effect.orDie),
      owner: input.owner,
      from: input.from,
      answer: yield* Deferred.make<RemoteBotAnswer>(),
    };
    yield* deliverToBot({
      kind: "request",
      from: input.from,
      remoteRequest: request,
      to: target,
      depth: input.depth ?? 1,
      text,
      attachments: input.attachments,
    });
    remoteRequests.set(request.id, request);
    return { bot: target, requestId: request.id };
  });

  const remoteAnswer: BotService["Service"]["remoteAnswer"] = Effect.fn("BotService.remoteAnswer")(
    function* (input) {
      const request = remoteRequests.get(input.requestId);
      if (request === undefined || request.owner !== input.owner)
        return yield* botError(
          "This machine has no open bot request with that id. It may have restarted before the bot answered.",
        );
      return yield* Deferred.await(request.answer).pipe(
        Effect.timeoutOption(input.timeoutMs),
        Effect.map(Option.getOrNull),
      );
    },
  );

  const deliverRemoteAnswer: BotService["Service"]["deliverRemoteAnswer"] = Effect.fn(
    "BotService.deliverRemoteAnswer",
  )(function* (input) {
    const asker = yield* store.get(input.to);
    if (asker === null) return;
    // A linked machine's answer resumes a run whose depth this machine did not keep.
    yield* deliverToBot({
      kind: "answer",
      from: input.from,
      to: asker,
      depth: 0,
      text: input.text,
      attachments: input.attachments,
    });
  });

  const startMaker: BotService["Service"]["startMaker"] = Effect.fn("BotService.startMaker")(
    function* (input) {
      yield* requireEnabled;
      const { projectId } = yield* scratchProject();
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const customPets = yield* pets.list.pipe(
        Effect.map((listed) => listed.custom),
        Effect.orElseSucceed(() => []),
      );
      const takenNames = (yield* store.list()).map((bot) => bot.name);
      // Full access: `create_bot` is refused below the broadest mode, as bots run in it.
      const launched = yield* threadLaunch
        .launch({
          commandId: CommandId.make(`bot-maker:${id}`),
          projectId,
          title: "New bot",
          titleRenamed: true,
          modelSelection: input.modelSelection,
          runtimeMode: "full-access",
          interactionMode: "default",
          workspaceStrategy: { type: "root" },
          initialMessage: {
            // The prefix hides this brief in clients; the model still reads it.
            messageId: MessageId.make(`${BOT_MAKER_MESSAGE_ID_PREFIX}${id}`),
            text: botMakerPrompt({ customPets, takenNames }),
            attachments: [],
          },
          createdBy: "agent",
          creationSource: "server",
        })
        .pipe(
          Effect.mapError((cause) => botError("Could not start the bot maker.", undefined, cause)),
        );
      return { threadId: launched.threadId };
    },
  );

  const activeRunId = Effect.fn("BotService.activeRunId")(function* (bot: Bot) {
    const shell = yield* threads
      .getThreadShell(bot.threadId)
      .pipe(
        Effect.mapError((cause) => botError("Could not read the bot's thread.", bot.id, cause)),
      );
    return shell?.activeRunId ?? null;
  });

  const offerChoices: BotService["Service"]["offerChoices"] = Effect.fn("BotService.offerChoices")(
    function* ({ bot, choices }) {
      const runId = yield* activeRunId(bot);
      if (runId === null) return yield* botError("This turn has already ended.", bot.id);
      yield* store.setReplyChoices(bot.id, { runId, choices });
    },
  );

  const stayQuiet: BotService["Service"]["stayQuiet"] = Effect.fn("BotService.stayQuiet")(
    function* (input) {
      const runId = yield* activeRunId(input.bot);
      const marked =
        runId === null ? false : yield* store.markQuiet(input.bot.id, runId, input.reason);
      if (!marked)
        return yield* botError(
          "Only a run nobody asked for (a routine, a webhook, a page action, a bot message, or news about a session, pull request or task) can stay quiet. Reply to the user instead.",
          input.bot.id,
        );
    },
  );

  const react: BotService["Service"]["react"] = Effect.fn("BotService.react")(function* (input) {
    const listed = yield* pets.list.pipe(
      Effect.mapError((cause) => botError("Could not read your pet.", input.bot.id, cause)),
    );
    const states = botPetStates(listed, input.bot.pet) ?? [];
    if (!states.includes(input.stateId)) {
      return yield* botError(
        `Your pet has no "${input.stateId}" state. Pick one of: ${states.join(", ")}.`,
        input.bot.id,
      );
    }
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const recent = (recentReactionMs.get(input.bot.id) ?? []).filter(
      (atMs) => nowMs - atMs < BOT_REACTION_WINDOW_MS,
    );
    if (recent.length >= BOT_REACTIONS_PER_WINDOW) return false;
    recentReactionMs.set(input.bot.id, [...recent, nowMs]);
    const reaction: BotReaction = { botId: input.bot.id, stateId: input.stateId };
    yield* SubscriptionRef.update(reactionsRef, (current) => [
      ...current.filter((entry) => entry.botId !== input.bot.id),
      reaction,
    ]);
    yield* Effect.sleep(BOT_REACTION_DURATION).pipe(
      Effect.andThen(
        SubscriptionRef.update(reactionsRef, (current) =>
          current.filter((entry) => entry !== reaction),
        ),
      ),
      Effect.forkIn(serviceScope),
    );
    return true;
  });

  const requireEmoji = (bot: Bot, emoji: string) =>
    isSingleEmoji(emoji)
      ? Effect.succeed(emoji.trim())
      : Effect.fail(botError(`"${emoji}" is not a single emoji. Pick one, like 👍.`, bot.id));

  const readMessage = Effect.fn("BotService.readMessage")(function* (
    bot: Bot,
    messageId: MessageId,
  ) {
    const messages = yield* threads
      .getMessagesById(bot.threadId, [messageId])
      .pipe(Effect.mapError((cause) => botError("Could not read the message.", bot.id, cause)));
    const message = messages.get(messageId);
    if (message === undefined) {
      return yield* botError("That message is not in the bot's chat.", bot.id);
    }
    return message;
  });

  // The message the user last typed into the bot's chat; wakes and agent sends do not count.
  const latestUserMessageId = Effect.fn("BotService.latestUserMessageId")(function* (bot: Bot) {
    const page = yield* threads
      .getTimelinePage(bot.threadId, {
        beforePosition: Number.POSITIVE_INFINITY,
        limit: 40,
        view: "messages",
      })
      .pipe(Effect.mapError((cause) => botError("Could not read your chat.", bot.id, cause)));
    let latest: { readonly position: number; readonly messageId: MessageId } | null = null;
    for (const row of page.items) {
      if (row.item.type !== "user_message" || row.item.createdBy !== "user") continue;
      if (latest === null || row.position > latest.position) {
        latest = { position: row.position, messageId: row.item.messageId };
      }
    }
    if (latest === null) {
      return yield* botError("The user has no message in your chat to react to.", bot.id);
    }
    return latest.messageId;
  });

  // Taking an emoji off reads its message again, for the run whose reply it was on.
  const noteUpdateReaction = (bot: Bot, messageId: MessageId, emoji: string, on: boolean) =>
    readMessage(bot, messageId).pipe(
      Effect.flatMap((message) =>
        message.role !== "assistant" || message.runId === null
          ? Effect.void
          : store.noteUpdateReaction(bot.id, message.runId, emoji, on),
      ),
      Effect.ignore({ log: true }),
    );

  const listMessageReactions = (threadId: ThreadId) =>
    store.listMessageReactions(threadId).pipe(Effect.map((reactions) => ({ reactions })));

  // The user's reactions waiting to wake each bot, by message and emoji so taking one off drops it.
  const pendingReactionWakes = new Map<BotId, Map<string, UserReaction>>();

  const wakeForReactions = Effect.fn("BotService.wakeForReactions")(function* (
    botId: BotId,
    reactions: ReadonlyArray<UserReaction>,
  ) {
    const bot = yield* store.get(botId);
    if (bot === null) return;
    const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
    if (refusal !== null) {
      yield* store.startActivity({ botId, trigger: "reaction", runId: null, skipped: refusal });
      return;
    }
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const sent = yield* threads
      .sendToThread({
        projectId: bot.projectId,
        commandId: CommandId.make(`bot-reaction:${id}`),
        threadId: bot.threadId,
        messageId: MessageId.make(`${BOT_REACTION_WAKE_MESSAGE_ID_PREFIX}${id}`),
        text: reactionWakeText(reactions),
        attachments: [],
        mode: "queue",
        ...unattendedRunContext(bot),
        ...(bot.routineModelSelection === null
          ? {}
          : { modelSelection: bot.routineModelSelection }),
        createdBy: "agent",
        creationSource: "server",
      })
      .pipe(Effect.mapError((cause) => botError("Could not wake the bot.", bot.id, cause)));
    const activityId = yield* store.startActivity({
      botId,
      trigger: "reaction",
      runId: sent.run.id,
    });
    yield* watchUnattendedRun({
      store,
      threads,
      bot,
      activityId,
      runId: sent.run.id,
      ...(bot.routineModelSelection === null
        ? {}
        : {
            routineModel: {
              used: bot.routineModelSelection,
              previous: (yield* withThreadState(bot)).modelSelection,
            },
          }),
    }).pipe(Effect.forkIn(serviceScope));
  });

  const flushReactionWakes = (botId: BotId) =>
    Effect.suspend(() => {
      const pending = pendingReactionWakes.get(botId);
      pendingReactionWakes.delete(botId);
      if (pending === undefined || pending.size === 0) return Effect.void;
      return wakeForReactions(botId, [...pending.values()]);
    }).pipe(
      Effect.catch((cause) =>
        Effect.logWarning("Could not wake a bot for the user's reactions", { botId, cause }),
      ),
    );

  const reactToMessage: BotService["Service"]["reactToMessage"] = Effect.fn(
    "BotService.reactToMessage",
  )(function* (input) {
    const bot = yield* requireBot(input.botId);
    if (bot.threadId !== input.threadId) {
      return yield* botError("Reactions work only in the bot's own chat.", bot.id);
    }
    const emoji = yield* requireEmoji(bot, input.emoji);
    const key = `${input.messageId}\u0000${emoji}`;
    if (!input.on) {
      yield* store.setMessageReaction({ ...input, emoji, by: "user", excerpt: "", on: false });
      pendingReactionWakes.get(bot.id)?.delete(key);
      yield* noteUpdateReaction(bot, input.messageId, emoji, false);
      return yield* listMessageReactions(bot.threadId);
    }
    const message = yield* readMessage(bot, input.messageId);
    const excerpt = reactionExcerpt(message.text);
    const added = yield* store.setMessageReaction({
      ...input,
      emoji,
      by: "user",
      excerpt,
      on: true,
    });
    if (added && message.role === "assistant" && message.runId !== null) {
      yield* store
        .noteUpdateReaction(bot.id, message.runId, emoji, true)
        .pipe(Effect.ignore({ log: true }));
    }
    // A plain thanks is only recorded; the bot reads it with its next turn.
    if (added && message.role === "assistant" && reactionWakesBot(emoji, message.text)) {
      const pending = pendingReactionWakes.get(bot.id);
      if (pending === undefined) {
        pendingReactionWakes.set(bot.id, new Map([[key, { emoji, excerpt }]]));
        yield* Effect.sleep(REACTION_WAKE_BATCH_MS).pipe(
          Effect.andThen(flushReactionWakes(bot.id)),
          Effect.forkIn(serviceScope),
        );
      } else {
        pending.set(key, { emoji, excerpt });
      }
    }
    return yield* listMessageReactions(bot.threadId);
  });

  const botReactToMessage: BotService["Service"]["botReactToMessage"] = Effect.fn(
    "BotService.botReactToMessage",
  )(function* (input) {
    const emoji = yield* requireEmoji(input.bot, input.emoji);
    const messageId = input.messageId ?? (yield* latestUserMessageId(input.bot));
    const message = yield* readMessage(input.bot, messageId);
    yield* store.setMessageReaction({
      botId: input.bot.id,
      threadId: input.bot.threadId,
      messageId,
      emoji,
      by: "bot",
      excerpt: reactionExcerpt(message.text),
      on: true,
    });
    return { messageId };
  });

  const subscribeMessageReactions: BotService["Service"]["subscribeMessageReactions"] = (input) =>
    Stream.concat(
      Stream.fromEffect(listMessageReactions(input.threadId)),
      store.messageReactionChanges.pipe(
        Stream.filter((threadId) => threadId === input.threadId),
        Stream.mapEffect(() => listMessageReactions(input.threadId)),
      ),
    );

  const listOkCards = (threadId: ThreadId) =>
    store.listOkCards(threadId).pipe(Effect.map((cards) => ({ cards })));

  const askOk: BotService["Service"]["askOk"] = Effect.fn("BotService.askOk")(function* (input) {
    const { bot, ...ask } = input;
    const since = DateTime.formatIso(
      DateTime.subtract(yield* DateTime.now, { hours: OK_DECLINE_QUIET_HOURS }),
    );
    if (wasDeclined(ask.title, yield* store.declinedOkTitles(bot.id, since))) {
      return yield* botError("The user said not now to this today. Do not ask again yet.", bot.id);
    }
    const card = yield* store.insertOkCard({ ...ask, botId: bot.id, threadId: bot.threadId });
    const runId = (yield* threads
      .getThreadShell(bot.threadId)
      .pipe(Effect.orElseSucceed(() => null)))?.activeRunId;
    const notice = {
      _tag: "needs_you",
      threadId: bot.threadId,
      title: card.title,
      request: "card",
      cardId: card.id,
      ...(card.detail === undefined ? {} : { detail: card.detail }),
    } as const;
    // The user may have left the chat since they started this run, so the bot itself tells them.
    if (runId == null || !(yield* store.setNotice(bot.id, runId, notice)))
      yield* store.setBotNotice(bot.id, { ...(runId == null ? {} : { runId }), notice });
    return { cardId: card.id };
  });

  const carryOutOk = Effect.fn("BotService.carryOutOk")(function* (
    bot: Bot,
    card: Pick<BotOkCard, "id" | "title" | "routine">,
  ) {
    if (card.routine !== undefined) {
      yield* scheduledTasks
        .upsert({
          commandId: CommandId.make(`bot-ok-routine:${card.id}`),
          title: card.title,
          prompt: card.routine.prompt,
          enabled: true,
          schedule: {
            type: "fixed_time",
            timeOfDay: card.routine.timeOfDay,
            ...(card.routine.weekdays === undefined ? {} : { weekdays: card.routine.weekdays }),
          },
          projectId: bot.projectId,
          threadId: bot.threadId,
          threadMode: "continue",
          workspaceStrategy: { type: "root" },
          modelSelection: bot.modelSelection,
          runtimeMode: "full-access",
          interactionMode: "default",
          createdBy: "user",
          creationSource: "server",
        })
        .pipe(
          Effect.mapError((cause) =>
            botError(`Could not make the routine: ${cause.message}`, bot.id, cause),
          ),
        );
      return;
    }
    yield* threads
      .sendToThread({
        projectId: bot.projectId,
        commandId: CommandId.make(`bot-ok:${card.id}`),
        threadId: bot.threadId,
        messageId: MessageId.make(`${BOT_OK_WAKE_MESSAGE_ID_PREFIX}${card.id}`),
        text: okApprovedWakeText(card),
        attachments: [],
        mode: "queue",
        createdBy: "user",
        creationSource: "server",
      })
      .pipe(Effect.mapError((cause) => botError("Could not wake the bot.", bot.id, cause)));
  });

  const answerOk: BotService["Service"]["answerOk"] = Effect.fn("BotService.answerOk")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      const card = yield* store.answerOkCard(
        bot.id,
        input.cardId,
        input.approve ? "approved" : "declined",
      );
      if (card === null) return yield* botError("That card was already answered.", bot.id);
      if (input.approve) {
        // Back to pending when it cannot be done, so the user can try again.
        yield* carryOutOk(bot, card).pipe(
          Effect.tapError(() =>
            store.reopenOkCard(bot.id, card.id, "approved").pipe(Effect.ignore),
          ),
        );
      }
      yield* store.clearCardNotice(bot.id, card.id).pipe(Effect.ignore({ log: true }));
      return yield* listOkCards(card.threadId);
    },
  );

  const undoOk: BotService["Service"]["undoOk"] = Effect.fn("BotService.undoOk")(function* (input) {
    const bot = yield* requireBot(input.botId);
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const refusal = undoOkRefusal(yield* store.listOkCards(bot.threadId), input.cardId, nowMs);
    if (refusal !== null) return yield* botError(refusal, bot.id);
    if (!(yield* store.reopenOkCard(bot.id, input.cardId, "declined"))) {
      return yield* botError("That card can no longer be undone.", bot.id);
    }
    return yield* listOkCards(bot.threadId);
  });

  /** Runs a failed routine again, as "Run now" does. */
  const rerunRoutine = Effect.fn("BotService.rerunRoutine")(function* (
    bot: Bot,
    taskId: ScheduledTaskId,
  ) {
    const { tasks } = yield* scheduledTasks
      .list()
      .pipe(Effect.mapError((cause) => botError("Could not read the routines.", bot.id, cause)));
    const task = tasks.find(({ id, threadId }) => id === taskId && threadId === bot.threadId);
    if (task === undefined) return yield* botError("That routine was deleted.", bot.id);
    if (task.lastRunStatus === "running")
      return yield* botError("That routine is already running.", bot.id);
    const started = yield* scheduledTasks
      .runNow({ id: taskId }, { retry: true })
      .pipe(Effect.mapError((cause) => botError(cause.message, bot.id, cause)));
    if (started.threadId === null)
      return yield* botError(started.task.lastRunError ?? "The routine could not start.", bot.id);
  });

  /** Sends a failed run's opening message again and follows the run it starts. */
  const resendRun = Effect.fn("BotService.resendRun")(function* (
    bot: Bot,
    claim: BotStore.RetryClaim,
  ) {
    const { messages } = yield* threads
      .getThreadRecords(bot.threadId, ["messages"], {
        messageRoles: ["user"],
        messageRunIds: [claim.runId],
      })
      .pipe(Effect.mapError((cause) => botError("Could not read the bot's chat.", bot.id, cause)));
    const opening = messages[0];
    if (opening === undefined)
      return yield* botError("Its message is no longer in the chat.", bot.id);
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    // Kept in front: the kind of wake is read from how its message's id starts.
    const messageId = MessageId.make(`${opening.id}:${id}`);
    // This run is followed below, so the event stream must not follow it too.
    forgetOldSends();
    seenBotSends.add(messageId);
    // A pull request's or a delegate's news is about work in the bot's own conversation.
    const inConversation = claim.trigger === "pr" || claim.trigger === "task";
    const { modelSelection: previous } = yield* withThreadState(bot);
    const used = inConversation ? null : bot.routineModelSelection;
    const sent = yield* threads
      .sendToThread({
        projectId: bot.projectId,
        commandId: CommandId.make(`bot-retry:${id}`),
        threadId: bot.threadId,
        messageId,
        ...(opening.senderThreadId === undefined ? {} : { senderThreadId: opening.senderThreadId }),
        ...(opening.scheduledTaskId === undefined
          ? {}
          : { scheduledTaskId: opening.scheduledTaskId }),
        text: opening.text,
        attachments: opening.attachments,
        ...(opening.context === undefined ? {} : { context: opening.context }),
        mode: "queue",
        ...(inConversation ? {} : unattendedRunContext(bot)),
        ...(used === null ? {} : { modelSelection: used }),
        createdBy: opening.createdBy,
        creationSource: opening.creationSource,
      })
      .pipe(Effect.mapError((cause) => botError("Could not start the run.", bot.id, cause)));
    const activityId = yield* store.startActivity({
      botId: bot.id,
      trigger: claim.trigger,
      runId: sent.run.id,
      askedByUser: true,
      ...(claim.about === null ? {} : { about: claim.about }),
      ...(claim.source === null ? {} : { source: claim.source }),
      ...(claim.scheduledTaskId === null ? {} : { scheduledTaskId: claim.scheduledTaskId }),
      ...(claim.fromBotId === null ? {} : { fromBotId: claim.fromBotId }),
      ...(claim.answerToBotId === null ? {} : { answerToBotId: claim.answerToBotId }),
    });
    const tracker =
      claim.answerToBotId === null
        ? undefined
        : yield* openAnswer(bot, claim.answerToBotId, sent.run.id, activityId, false, 1);
    yield* watchUnattendedRun({
      store,
      threads,
      bot,
      activityId,
      runId: sent.run.id,
      ...(used === null ? {} : { routineModel: { used, previous } }),
      ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, false) }),
    }).pipe(Effect.forkIn(serviceScope));
  });

  // Not interrupted by the asking client leaving, which would lose or repeat the claimed run.
  const retryRun: BotService["Service"]["retryRun"] = Effect.fn("BotService.retryRun")(function* (
    input,
  ) {
    yield* requireEnabled;
    const bot = yield* requireBot(input.botId);
    const shell = yield* threads
      .getThreadShell(bot.threadId)
      .pipe(Effect.orElseSucceed(() => null));
    if (shell?.limitRecovery?.autoResume === true && shell.limitRecovery.runId === input.runId)
      return yield* botError("It goes on by itself when your usage limit resets.", bot.id);
    const claimedAt = yield* DateTime.now;
    const claim = yield* store.claimRetry(bot.id, input.runId);
    if (claim === null)
      return yield* botError("That run can't be run again, or it already was.", bot.id);
    yield* (
      claim.trigger === "routine" && claim.scheduledTaskId !== null
        ? rerunRoutine(bot, claim.scheduledTaskId)
        : resendRun(bot, claim)
    ).pipe(
      // It can fail after its message went out; giving the claim back would then repeat the work.
      Effect.tapError(() =>
        threads.getThreadRecords(bot.threadId, ["runs"]).pipe(
          Effect.flatMap(({ runs }) =>
            runs.some((run) => DateTime.isGreaterThanOrEqualTo(run.requestedAt, claimedAt))
              ? Effect.void
              : store.releaseRetry(claim.activityId),
          ),
          Effect.ignore({ log: true }),
        ),
      ),
    );
    return { bot: yield* withThreadState(yield* requireBot(bot.id)) };
  }, Effect.uninterruptible);

  const subscribeOkCards: BotService["Service"]["subscribeOkCards"] = (input) =>
    Stream.concat(
      Stream.fromEffect(listOkCards(input.threadId)),
      store.okCardChanges.pipe(
        Stream.filter((threadId) => threadId === input.threadId),
        Stream.mapEffect(() => listOkCards(input.threadId)),
      ),
    );

  const deletePet: BotService["Service"]["deletePet"] = Effect.fn("BotService.deletePet")(
    function* (input) {
      if (!isBuiltInBotPetId(input.petId)) {
        const users = yield* store.list().pipe(
          Effect.map((bots) => bots.filter((bot) => bot.pet === input.petId)),
          Effect.mapError((cause) => new BotPetStorageError({ operation: "read", cause })),
        );
        if (users.length > 0) {
          return yield* new BotPetInUseError({
            petId: input.petId,
            botNames: users.map((bot) => bot.name),
          });
        }
      }
      yield* pets.delete(input);
    },
  );

  // Which threads are bots' own, which threads bots watch here, and which bots watch every
  // session, kept in memory so the domain event stream is filtered without a query per event.
  const index = yield* Ref.make({
    botThreads: new Map<ThreadId, BotId>(),
    watches: new Map<ThreadId, ReadonlyArray<BotWatch>>(),
    ended: new Map<ThreadId, ReadonlyArray<EndedWatch>>(),
    watchAll: [] as ReadonlyArray<BotId>,
    botProjects: new Set<ProjectId>(),
  });
  // Serialized, so a reload that read the database earlier never lands after a later one.
  const reloadLock = yield* Semaphore.make(1);
  const reloadIndex = Effect.gen(function* () {
    const bots = yield* store.listIndex();
    const watches = yield* store.listWatches();
    const byThread = new Map<ThreadId, Array<BotWatch>>();
    // Sessions on linked machines are followed over the link by `RemoteBots`, not here.
    for (const watch of watches.filter((candidate) => candidate.remote === null)) {
      byThread.set(watch.threadId, [...(byThread.get(watch.threadId) ?? []), watch]);
    }
    const ended = new Map<ThreadId, Array<EndedWatch>>();
    for (const watch of yield* store.listEndedWatches()) {
      ended.set(watch.threadId, [...(ended.get(watch.threadId) ?? []), watch]);
    }
    yield* Ref.set(index, {
      botThreads: new Map(bots.map((bot) => [bot.threadId, bot.botId])),
      watches: byThread,
      ended,
      watchAll: bots.filter((bot) => bot.watchAll !== "off").map((bot) => bot.botId),
      botProjects: new Set(bots.map((bot) => bot.projectId)),
    });
  }).pipe(
    reloadLock.withPermits(1),
    Effect.catch((cause) => Effect.logWarning("Could not index bot sessions", { cause })),
  );
  // One check at a time, so two events for one transition wake the bot once.
  const watchLock = yield* Semaphore.make(1);
  // Who asked for each recent stop, from its interrupt request, read when the run ends.
  const stoppers = new Map<RunId, "user" | "agent">();

  /** Puts an unattended wake in the bot's thread and follows the run it starts. */
  const sendWake = Effect.fn("BotService.sendWake")(function* (
    bot: Bot,
    text: string,
    options: {
      readonly notice?: BotRunNotice;
      readonly about?: string | undefined;
      readonly label?: string;
      /** When the session began, so one a bot's request started counts as that request's work. */
      readonly sessionStartedAtMs?: number;
      readonly source: string;
      readonly trigger?: BotRunTrigger;
      readonly attachments?: ReadonlyArray<ChatAttachment>;
    },
  ) {
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const engagement = yield* engagementNote(store, threads, bot, options.source);
    const sent = yield* threads
      .sendToThread({
        projectId: bot.projectId,
        commandId: CommandId.make(`bot-session:${id}`),
        threadId: bot.threadId,
        messageId: MessageId.make(`${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}${id}`),
        text: engagement === "" ? text : `${text}\n\n${engagement}`,
        attachments: options.attachments ?? [],
        mode: "queue",
        ...unattendedRunContext(bot),
        ...(bot.routineModelSelection === null
          ? {}
          : { modelSelection: bot.routineModelSelection }),
        createdBy: "agent",
        creationSource: "server",
      })
      .pipe(Effect.mapError((cause) => botError("Could not wake the bot.", bot.id, cause)));
    yield* Effect.gen(function* () {
      const startedAtMs = options.sessionStartedAtMs;
      const tracker =
        startedAtMs === undefined
          ? undefined
          : joinAnswer(bot.id, sent.run.id, (open) => startedAtMs >= open.startedAtMs);
      const activityId = yield* store.startActivity({
        botId: bot.id,
        trigger: options.trigger ?? "session",
        runId: sent.run.id,
        source: options.source,
        about: options.about,
        ...(typeof tracker?.asker === "string" ? { answerToBotId: tracker.asker } : {}),
        ...(options.notice === undefined ? {} : { notice: options.notice }),
      });
      tracker?.activityIds.push(activityId);
      yield* watchUnattendedRun({
        store,
        threads,
        bot,
        activityId,
        runId: sent.run.id,
        ...(options.label === undefined ? {} : { label: options.label }),
        ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, true) }),
        ...(bot.routineModelSelection === null
          ? {}
          : {
              routineModel: {
                used: bot.routineModelSelection,
                previous: (yield* withThreadState(bot)).modelSelection,
              },
            }),
      }).pipe(Effect.forkIn(serviceScope));
    }).pipe(
      // The message is out, so a caller told of a failure would send it again.
      Effect.catch((cause) =>
        Effect.logWarning("Could not follow a bot's wake", { botId: bot.id, cause }),
      ),
    );
  });

  // When each bot last took a glance, to drop the ones that come too soon after it.
  const lastGlanceAtMs = new Map<BotId, number>();

  const screenGlance: BotService["Service"]["screenGlance"] = Effect.fn("BotService.screenGlance")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
      const step = screenGlanceStep({ bot, lastGlanceAtMs: lastGlanceAtMs.get(bot.id), nowMs });
      if (step !== "wake") return;
      lastGlanceAtMs.set(bot.id, nowMs);
      const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
      if (refusal !== null) {
        yield* store.startActivity({
          botId: bot.id,
          trigger: "glance",
          runId: null,
          skipped: refusal,
        });
        return;
      }
      yield* sendWake(bot, screenGlanceWakeText(input), {
        trigger: "glance",
        source: "glance",
        about: input.appName,
        attachments: input.attachments,
      });
    },
  );

  const skipWake = (bot: Bot, refusal: string) =>
    store.startActivity({ botId: bot.id, trigger: "session", runId: null, skipped: refusal });

  // Watches whose last wake the bot could not take (paused, off, at a cap or past the follow-up
  // limit), by `watchKey`. Their transitions stay unseen and wake it once it can take them.
  const deferred = new Set<string>();
  const watchKey = (watch: Pick<BotWatch, "botId" | "threadId">) =>
    `${watch.botId}:${watch.threadId}`;

  /** Whether a held-back wake for `watch` could go through now. */
  const canWakeNow = Effect.fn("BotService.canWakeNow")(function* (watch: BotWatch) {
    const bot = yield* store.get(watch.botId);
    if (bot === null || (yield* unattendedRunRefusal(store, serverSettings, bot)) !== null)
      return false;
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    return watch.goal === null || goalWakeStep(watch.followUps, nowMs).step !== "skip";
  });

  /** Adds what a waiting session asks, so the user can answer from the notification. */
  const wakeNotice = Effect.fn("BotService.wakeNotice")(function* (
    notice: BotRunNotice | undefined,
    session: WakeSession,
    wakes: ReadonlyArray<BotSessionWake>,
  ) {
    if (notice?._tag !== "needs_you") return notice;
    if (session.environmentId === undefined) return yield* withPendingRequest(threads, notice);
    const detail = wakes.find((wake) => wake.kind === "needs-input")?.excerpt;
    return {
      ...notice,
      environmentId: EnvironmentId.make(session.environmentId),
      ...(detail === undefined ? {} : { detail }),
    };
  });

  /** New transitions of one session a bot watches, and the keys that mark them seen. */
  interface WatchNews {
    readonly watch: BotWatch;
    readonly session: WakeSession;
    readonly wakes: ReadonlyArray<BotSessionWake>;
    readonly keys: ReadonlyArray<string>;
    readonly note?: string;
    readonly sessionStartedAtMs?: number;
  }

  /**
   * Wakes the bot once for new transitions of sessions it watches, each within its goal's budget,
   * and marks them seen. The ones it could not take stay unseen and wake it later.
   */
  const wakeForSessions = Effect.fn("BotService.wakeForSessions")(function* (
    botId: BotId,
    news: ReadonlyArray<WatchNews>,
  ) {
    const bot = yield* store.get(botId);
    if (bot === null) return;
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const taken = [];
    for (const item of news) {
      // Only a look at the work counts against a goal's follow-ups, not a note that it was set aside.
      const budget =
        item.watch.goal === null || !item.wakes.some(isActionableWake)
          ? null
          : goalWakeStep(item.watch.followUps, nowMs);
      if (budget?.step === "skip") deferred.add(watchKey(item.watch));
      else taken.push({ ...item, budget, limitReached: budget?.step === "limit-reached" });
    }
    if (taken.length === 0) return;
    const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
    if (refusal !== null) {
      if (taken.some(({ watch }) => !deferred.has(watchKey(watch)))) yield* skipWake(bot, refusal);
      for (const { watch } of taken) deferred.add(watchKey(watch));
      return;
    }
    let notice: BotRunNotice | undefined;
    for (const { watch, session, wakes, limitReached } of taken) {
      notice ??= yield* wakeNotice(
        sessionWakeNotice({ wakes, threadId: watch.threadId, title: session.title, limitReached }),
        session,
        wakes,
      );
    }
    const labels = taken.flatMap(({ session, budget, limitReached }) =>
      budget === null
        ? []
        : limitReached
          ? [`Stopped following up on "${session.title}": daily limit reached.`]
          : [`Checked "${session.title}" against its goal.`],
    );
    const startedAtMs = taken.flatMap((item) => item.sessionStartedAtMs ?? []);
    const text = botSessionWakeText(taken.map((item) => ({ ...item, goal: item.watch.goal })));
    yield* sendWake(bot, text + taken.map((item) => item.note ?? "").join(""), {
      ...(notice === undefined ? {} : { notice }),
      about: taken.map(({ session }) => session.title).join(", "),
      ...(labels.length === 0 ? {} : { label: labels.join(" ") }),
      ...(startedAtMs.length === 0 ? {} : { sessionStartedAtMs: Math.max(...startedAtMs) }),
      source: updateSource("session", taken.length === 1 ? taken[0]!.watch.threadId : "all"),
    });
    for (const { watch, keys, budget } of taken) {
      deferred.delete(watchKey(watch));
      if (budget !== null) yield* store.setFollowUps(botId, watch.threadId, budget.followUps);
      yield* store.setWakeKeys(botId, watch.threadId, rememberWakeKeys(watch.recentWakeKeys, keys));
    }
  });

  // Sessions that ended a run, waiting to wake each bot together, by `watchKey`. They stay unseen
  // until then, so a restart finds them again.
  const endedSessions = new Map<BotId, Map<string, WatchNews>>();

  const flushEnded = Effect.fn("BotService.flushEnded")(function* (botId: BotId) {
    const held = endedSessions.get(botId);
    endedSessions.delete(botId);
    if (held === undefined) return;
    const watches = new Map((yield* store.listWatches()).map((watch) => [watchKey(watch), watch]));
    const news: Array<WatchNews> = [];
    for (const [key, item] of held) {
      const watch = watches.get(key);
      if (watch === undefined || freshWakes(item.wakes, watch.recentWakeKeys).length === 0)
        continue;
      if (watch.remote !== null) {
        news.push({ ...item, watch });
        continue;
      }
      // Sent back to work meanwhile: its next end wakes the bot instead.
      const shell = yield* threads.getThreadShell(watch.threadId);
      if (shell === null || shell.activeRunId !== null) continue;
      news.push({ ...item, watch, wakes: yield* withSessionText(shell, item.wakes) });
    }
    yield* wakeForSessions(botId, news);
    yield* reloadIndex;
  });

  /** Wakes the bot at once for what cannot wait, and with others soon for a run that ended. */
  const tellBot = Effect.fn("BotService.tellBot")(function* (news: WatchNews) {
    const { botId } = news.watch;
    if (!news.wakes.every(isRunEnd)) return yield* wakeForSessions(botId, [news]);
    const held = endedSessions.get(botId);
    if (held !== undefined) {
      held.set(watchKey(news.watch), news);
      return;
    }
    endedSessions.set(botId, new Map([[watchKey(news.watch), news]]));
    yield* watchLock
      .withPermits(1)(flushEnded(botId))
      .pipe(
        Effect.delay(WAKE_BATCH),
        Effect.catch((cause) =>
          Effect.logWarning("Could not wake a bot for sessions that ended", { botId, cause }),
        ),
        Effect.andThen(settleHeldAnswers(botId)),
        Effect.forkIn(serviceScope),
      );
  });

  /** The transitions a session here shows: its state, then the event that prompted the check. */
  const sessionCandidates = (
    shell: OrchestrationV2ThreadShell,
    signal: WatchSignal | undefined,
  ) => {
    const fromMessage =
      signal !== undefined && "userMessage" in signal
        ? userMessageWake(signal.userMessage.id, signal.userMessage.text)
        : (signal?.wake ?? null);
    return [sessionStateWake(shell), fromMessage].filter((wake) => wake !== null);
  };

  const sessionStateWake = (shell: OrchestrationV2ThreadShell) =>
    botSessionWake(shell, shell.latestRunId === null ? undefined : stoppers.get(shell.latestRunId));

  /** Adds what a session's open request asks, or the last reply of the run that finished. */
  const withSessionText = Effect.fn("BotService.withSessionText")(function* (
    shell: OrchestrationV2ThreadShell,
    wakes: ReadonlyArray<BotSessionWake>,
  ) {
    const excerptFor = Effect.fnUntraced(function* (wake: BotSessionWake) {
      if (wake.kind === "needs-input") {
        const asked = yield* pendingRequestText(threads, shell);
        return asked?.trim().replaceAll(/\s+/g, " ").slice(0, 400);
      }
      if (wake.kind !== "finished" || shell.latestRunId === null) return undefined;
      const { messages } = yield* threads.getThreadRecords(shell.id, ["messages"], {
        messageRoles: ["assistant"],
        messageRunIds: [shell.latestRunId],
      });
      const reply = messages.findLast((message) => message.text.trim() !== "");
      return reply === undefined ? undefined : replyExcerpt(reply.text);
    });
    return yield* Effect.forEach(wakes, (wake) =>
      excerptFor(wake).pipe(
        // The wake itself matters more than what it quotes.
        Effect.orElseSucceed(() => undefined),
        Effect.map((excerpt) => (excerpt ? { ...wake, excerpt } : wake)),
      ),
    );
  });

  /** Ends a watch without waking the bot, and logs why so the user can turn it back on. */
  const endWatchQuietly = Effect.fn("BotService.endWatchQuietly")(function* (
    watch: BotWatch,
    reason: BotWatchEndReason,
    described: string,
  ) {
    if (!(yield* store.endWatch(watch.botId, watch.threadId, reason))) return;
    yield* store.logAction(watch.botId, watchEndText(reason, described));
  });

  const checkWatchedThread = (threadId: ThreadId, signal?: WatchSignal) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const all = (yield* Ref.get(index)).watches.get(threadId) ?? [];
        if (all.length === 0) return;
        const shell = yield* threads.getThreadShell(threadId);
        const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
        const watches: Array<BotWatch> = [];
        for (const watch of all) {
          const reason = watchEndReason(shell, watch, nowMs);
          if (reason === null) watches.push(watch);
          else
            yield* endWatchQuietly(
              watch,
              reason,
              shell === null ? `"${watch.title}"` : yield* describeForLog(shell),
            );
        }
        if (watches.length < all.length) yield* reloadIndex;
        if (shell === null || watches.length === 0) return;
        const candidates = sessionCandidates(shell, signal);
        const keys = candidates.map((wake) => wake.key);
        let woke = false;
        for (const watch of watches) {
          const fresh = freshWakes(candidates, watch.recentWakeKeys);
          if (fresh.length === 0) continue;
          woke = true;
          yield* Effect.gen(function* () {
            const waiting = fresh.some((wake) => wake.kind === "needs-input");
            yield* tellBot({
              watch,
              session: { threadId, title: shell.title },
              // A held run's end is read when it goes out.
              wakes: fresh.every(isRunEnd) ? fresh : yield* withSessionText(shell, fresh),
              keys,
              note: waiting ? yield* pendingSecretWakeNote(threads, shell) : "",
              sessionStartedAtMs: DateTime.toEpochMillis(shell.createdAt),
            });
          }).pipe(
            Effect.catch((cause) =>
              Effect.logWarning("Could not wake a bot for its session", {
                botId: watch.botId,
                threadId,
                cause,
              }),
            ),
          );
        }
        if (woke) yield* reloadIndex;
      }).pipe(
        Effect.catch((cause) => Effect.logWarning("Could not check a watched thread", { cause })),
      ),
    );

  /** Brings back the watches of a thread that `change` undoes the quiet end of. */
  const reviveWatches = Effect.fn("BotService.reviveWatches")(function* (
    threadId: ThreadId,
    change: "unarchived" | "unsettled" | "new-work",
  ) {
    const ended = (yield* Ref.get(index)).ended.get(threadId) ?? [];
    const revived = ended.filter((watch) => watchRevives(watch.reason, change, watch.startedByBot));
    if (revived.length === 0) return false;
    for (const watch of revived) yield* store.reviveWatch(watch.botId, threadId);
    yield* reloadIndex;
    return true;
  });

  // Transitions waiting to wake each bot that watches every session, and the keys of the ones
  // each was told of per session. Neither outlives the server: a restart catches up on watched
  // sessions only.
  const watchAllBatches = new Map<BotId, ReadonlyArray<WatchAllEntry>>();
  const watchAllSeen = new Map<BotId, Map<ThreadId, ReadonlyArray<string>>>();
  // Patterns noticed across sessions, waiting to join each such bot's next wake.
  const watchAllNotices = new Map<BotId, ReadonlyArray<WorkNotice>>();
  // Sessions that finished needing nothing, waiting to be mentioned at each such bot's next wake.
  const watchAllFinished = new Map<BotId, ReadonlyArray<WatchAllEntry>>();

  // Bots that cannot take what waits for them now; it goes out once they can.
  const watchAllHeld = new Set<BotId>();

  const sendWatchAll = Effect.fn("BotService.sendWatchAll")(function* (
    bot: Bot,
    gathered: ReadonlyArray<WatchAllEntry>,
  ) {
    const noticed = watchAllNotices.get(bot.id) ?? [];
    const notices = noticed.slice(-WATCH_ALL_NOTICES_KEPT).map((notice) => notice.text);
    // Only what still stands: a request answered or a session back at work has nothing to tell.
    const batch: Array<WatchAllEntry> = [];
    for (const entry of gathered) {
      const shell = yield* threads.getThreadShell(entry.session.threadId as ThreadId);
      const current = shell === null ? null : sessionStateWake(shell);
      const wakes = entry.wakes.filter((wake) => wake.key === current?.key);
      if (wakes.length > 0) batch.push({ ...entry, wakes });
    }
    if (batch.length === 0 && notices.length === 0) return;
    const waiting = batch.find((entry) => entry.wakes.some((wake) => wake.kind === "needs-input"));
    const notice =
      waiting === undefined
        ? undefined
        : sessionWakeNotice({
            wakes: waiting.wakes,
            threadId: waiting.session.threadId as ThreadId,
            title: waiting.session.title,
            limitReached: false,
          });
    const changed = new Set(batch.map((entry) => entry.session.threadId));
    const finished =
      batch.length === 0
        ? []
        : (watchAllFinished.get(bot.id) ?? []).filter(
            (entry) => !changed.has(entry.session.threadId),
          );
    const text =
      batch.length === 0
        ? workNoticesText(notices, "alone")
        : notices.length === 0
          ? watchAllWakeText(batch, finished)
          : `${watchAllWakeText(batch, finished)}\n\n${workNoticesText(notices, "after-changes")}`;
    yield* sendWake(bot, text, {
      ...(notice === undefined ? {} : { notice }),
      ...(batch.length === 0 ? { label: "Noticed a pattern across sessions." } : {}),
      source: updateSource("session", "all"),
    });
    if (batch.length > 0) watchAllFinished.delete(bot.id);
    if (noticed.length === 0) return;
    // Told only once sent: a restart finds the ones still waiting here again.
    yield* store
      .markNoticesTold(
        bot.id,
        noticed.flatMap((notice) => notice.keys),
      )
      .pipe(Effect.ignore({ log: true }));
    const later = (watchAllNotices.get(bot.id) ?? []).filter((notice) => !noticed.includes(notice));
    if (later.length === 0) {
      watchAllNotices.delete(bot.id);
      return;
    }
    watchAllNotices.set(bot.id, later);
    watchAllHeld.add(bot.id);
  });

  const flushWatchAll = Effect.fn("BotService.flushWatchAll")(
    function* (botId: BotId) {
      const bot = yield* store.get(botId);
      if (bot === null || bot.watchAll === "off") {
        watchAllBatches.delete(botId);
        watchAllNotices.delete(botId);
        watchAllHeld.delete(botId);
        return;
      }
      const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
      if (refusal !== null) {
        if (!watchAllHeld.has(botId)) yield* skipWake(bot, refusal);
        watchAllHeld.add(botId);
        return;
      }
      const gathered = watchAllBatches.get(botId) ?? [];
      watchAllBatches.delete(botId);
      watchAllHeld.delete(botId);
      yield* sendWatchAll(bot, gathered).pipe(
        Effect.tapError(() =>
          Effect.sync(() => {
            const since = watchAllBatches.get(botId) ?? [];
            watchAllBatches.set(botId, since.reduce(addToWatchAllBatch, gathered));
          }),
        ),
      );
    },
    (effect, botId) =>
      effect.pipe(
        Effect.catch((cause) => {
          watchAllHeld.add(botId);
          return Effect.logWarning("Could not wake a bot watching every session", { botId, cause });
        }),
      ),
  );

  /**
   * Queues a session's failure or request for every bot watching all sessions here, batched. A
   * plain finish waits for that bot's next wake, and the morning brief.
   */
  const noteForWatchAll = Effect.fn("BotService.noteForWatchAll")(function* (threadId: ThreadId) {
    const current = yield* Ref.get(index);
    if (current.watchAll.length === 0 || current.botThreads.has(threadId)) return;
    const shell = yield* threads.getThreadShell(threadId);
    // Bots' own threads, and work that lives inside another thread's view, are not sessions.
    if (
      shell === null ||
      current.botProjects.has(shell.projectId) ||
      shell.lineage.relationshipToParent === "subagent" ||
      shell.lineage.sideChat === true ||
      shell.lineage.workflowStep === true
    )
      return;
    const wake = sessionStateWake(shell);
    if (wake === null) return;
    const candidates = [wake];
    const keys = [wake.key];
    const watchedBy = new Set((current.watches.get(threadId) ?? []).map((watch) => watch.botId));
    for (const botId of current.watchAll) {
      if (watchedBy.has(botId)) continue;
      const seenByThread = watchAllSeen.get(botId) ?? new Map<ThreadId, ReadonlyArray<string>>();
      if (seenByThread.size > SEEN_MESSAGES_KEPT) seenByThread.clear();
      watchAllSeen.set(botId, seenByThread);
      const seen = seenByThread.get(threadId) ?? [];
      const fresh = freshWakes(candidates, seen);
      seenByThread.set(threadId, rememberWakeKeys(seen, keys));
      const session = { threadId, title: shell.title };
      const finished = fresh.filter((wake) => wake.kind === "finished");
      if (finished.length > 0)
        watchAllFinished.set(
          botId,
          addToWatchAllBatch(watchAllFinished.get(botId) ?? [], { session, wakes: finished }).slice(
            -WATCH_ALL_FINISHED_KEPT,
          ),
        );
      const urgent = fresh.filter(wakesWatchAll);
      if (urgent.length === 0) continue;
      const pending = watchAllBatches.get(botId);
      watchAllBatches.set(
        botId,
        addToWatchAllBatch(pending ?? [], {
          session,
          wakes: yield* withSessionText(shell, urgent),
        }),
      );
      // The first transition opens the window; the rest join it.
      if (pending === undefined) {
        yield* flushWatchAll(botId).pipe(Effect.delay(WAKE_BATCH), Effect.forkIn(serviceScope));
      }
    }
  });

  const isNoticedSession = (
    shell: OrchestrationV2ThreadShell,
    current: {
      readonly botThreads: ReadonlyMap<ThreadId, BotId>;
      readonly botProjects: ReadonlySet<ProjectId>;
    },
  ) =>
    !current.botThreads.has(shell.id) &&
    !current.botProjects.has(shell.projectId) &&
    isListedThreadLineage(shell.lineage);

  const noticeDay = DateTime.withCurrentZoneLocal(DateTime.nowInCurrentZone).pipe(
    Effect.map((now) => {
      const start = DateTime.toUtc(DateTime.startOf(now, "day"));
      return { sinceMs: DateTime.toEpochMillis(start), day: DateTime.formatIso(start) };
    }),
  );

  /** Queues the notices new to each bot watching every session for its next batched wake. */
  const deliverNotices = Effect.fn("BotService.deliverNotices")(function* (
    notices: ReadonlyArray<WorkNotice>,
  ) {
    if (notices.length === 0) return;
    for (const botId of (yield* Ref.get(index)).watchAll) {
      const untold = new Set(
        yield* store.untoldNotices(
          botId,
          notices.flatMap((notice) => notice.keys),
        ),
      );
      const pending = watchAllNotices.get(botId);
      for (const key of (pending ?? []).flatMap((notice) => notice.keys)) untold.delete(key);
      const fresh = notices.filter((notice) => notice.keys.some((key) => untold.has(key)));
      if (fresh.length === 0) continue;
      watchAllNotices.set(botId, [...(pending ?? []), ...fresh]);
      if (pending === undefined && !watchAllBatches.has(botId))
        yield* flushWatchAll(botId).pipe(Effect.delay(WAKE_BATCH), Effect.forkIn(serviceScope));
    }
  });

  // Failing commands seen today, in memory only: a restart starts the day's count over.
  let failuresToday: ReadonlyArray<CommandFailure> = [];

  /** Remembers a failing test or check in a session, and notices one that keeps failing. */
  const noteCommandFailure = Effect.fn("BotService.noteCommandFailure")(function* (
    threadId: ThreadId,
    command: { readonly input: string; readonly output?: string | undefined },
  ) {
    const current = yield* Ref.get(index);
    if (current.watchAll.length === 0 || current.botThreads.has(threadId)) return;
    const signatures = failureSignatures(command.input, command.output ?? "");
    if (signatures.length === 0) return;
    const shell = yield* threads.getThreadShell(threadId);
    if (shell === null || !isNoticedSession(shell, current)) return;
    const { sinceMs, day } = yield* noticeDay;
    const atMs = DateTime.toEpochMillis(yield* DateTime.now);
    failuresToday = [
      ...failuresToday.filter((failure) => failure.atMs >= sinceMs),
      ...signatures.map((signature) => ({ ...signature, threadId, title: shell.title, atMs })),
    ].slice(-FAILURES_KEPT);
    yield* deliverNotices(repeatedFailures(failuresToday, sinceMs, day));
  });

  const sweepNotices = Effect.gen(function* () {
    const current = yield* Ref.get(index);
    if (current.watchAll.length === 0) return;
    const snapshot = yield* threads.getShellSnapshot({ location: "active" });
    const sessions = snapshot.threads.filter((shell) => isNoticedSession(shell, current));
    const { sinceMs, day } = yield* noticeDay;
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    yield* deliverNotices([
      ...greenPullRequests(sessions, nowMs),
      ...similarNewSessions(sessions, sinceMs, day),
    ]);
  }).pipe(Effect.catch((cause) => Effect.logWarning("Could not look across sessions", { cause })));

  const remoteWatches: BotService["Service"]["remoteWatches"] = Effect.fn(
    "BotService.remoteWatches",
  )(function* () {
    // A watch the bot let go is followed too, so new work there brings it back.
    const watches = [
      ...(yield* store.listWatches()),
      ...(yield* store.listWatches("let-go")),
    ].filter((watch) => watch.remote !== null);
    const bots = new Map((yield* store.list()).map((bot) => [bot.id, bot]));
    const followed = [];
    for (const watch of watches) {
      const bot = bots.get(watch.botId);
      if (bot === undefined || watch.remote === null) continue;
      const retry = deferred.has(watchKey(watch)) && (yield* canWakeNow(watch));
      followed.push({ bot, threadId: watch.threadId, ...watch.remote, retry });
    }
    return followed;
  });

  const remoteSessionWake: BotService["Service"]["remoteSessionWake"] = (input) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const { environmentId, machine, threadId, title } = input;
        const watches = (yield* store.listWatches()).filter(
          (watch) =>
            watch.threadId === threadId && watch.remote?.environmentId === input.environmentId,
        );
        const keys = [...input.wakes.map((wake) => wake.key), ...(input.seen ?? [])];
        for (const watch of watches) {
          const fresh = freshWakes(input.wakes, watch.recentWakeKeys);
          if (fresh.length === 0) continue;
          yield* tellBot({
            watch,
            session: { threadId, title, machine, environmentId },
            wakes: fresh,
            keys,
            note: input.note ?? "",
          });
        }
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not follow a session on a linked machine", { cause }),
        ),
      ),
    );

  const remoteSessionRead: BotService["Service"]["remoteSessionRead"] = Effect.fn(
    "BotService.remoteSessionRead",
  )(function* (input) {
    const { thread } = input.read;
    const wakes = remoteSessionWakes(input.read);
    yield* watchLock.withPermits(1)(
      Effect.gen(function* () {
        const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
        const here = (watch: BotWatch) =>
          watch.threadId === thread.threadId && watch.remote?.environmentId === input.environmentId;
        for (const watch of (yield* store.listWatches()).filter(here)) {
          const reason = remoteWatchEndReason(thread, watch, nowMs);
          // Sent back to work before the bot was woken: its next end wakes it instead.
          if (thread.activeRunId !== null) endedSessions.get(watch.botId)?.delete(watchKey(watch));
          if (reason === null) continue;
          yield* endWatchQuietly(watch, reason, `"${thread.title}" on ${input.machine}`);
        }
        // A watch the bot let go comes back on new work, and stops being followed once it rests.
        for (const watch of (yield* store.listWatches("let-go")).filter(here)) {
          const step = letGoStep(thread, watch, wakes, nowMs);
          if (step === "revive") yield* store.reviveWatch(watch.botId, watch.threadId);
          else if (step !== null) yield* store.endWatch(watch.botId, watch.threadId, step);
        }
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not update watches on a linked machine", { cause }),
        ),
      ),
    );
    yield* remoteSessionWake({
      environmentId: input.environmentId,
      machine: input.machine,
      threadId: thread.threadId,
      title: thread.title,
      wakes,
    });
  });

  const remoteSessionGone: BotService["Service"]["remoteSessionGone"] = (input) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const here = (watch: BotWatch) =>
          watch.threadId === input.threadId && watch.remote?.environmentId === input.environmentId;
        for (const watch of (yield* store.listWatches()).filter(here))
          yield* endWatchQuietly(watch, "deleted", `"${watch.title}" on ${input.machine}`);
        for (const watch of (yield* store.listWatches("let-go")).filter(here))
          yield* store.endWatch(watch.botId, watch.threadId, "deleted");
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not end watches of a session gone from a linked machine", {
            cause,
          }),
        ),
      ),
    );

  const remoteBotSent: BotService["Service"]["remoteBotSent"] = (input) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const botId = (yield* Ref.get(index)).botThreads.get(input.botThreadId);
        if (botId === undefined) return;
        const watch = (yield* store.listWatches()).find(
          (candidate) =>
            candidate.botId === botId &&
            candidate.threadId === input.threadId &&
            candidate.remote?.environmentId === input.environmentId,
        );
        const key = botSentKey(input.messageId);
        if (watch === undefined || watch.recentWakeKeys.includes(key)) return;
        yield* store.setWakeKeys(
          botId,
          input.threadId,
          rememberWakeKeys(watch.recentWakeKeys, [key]),
        );
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not note a bot's follow-up on a linked machine", { cause }),
        ),
      ),
    );

  const logRemoteAnswer: BotService["Service"]["logRemoteAnswer"] = (input) =>
    store.logAction(input.bot.id, input.logged);

  const remoteSessionStep: BotService["Service"]["remoteSessionStep"] = (threadId, item) =>
    item === null ? endSessionSteps(threadId) : noteSessionStep(threadId, item);

  const remoteContactLost: BotService["Service"]["remoteContactLost"] = (input) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const watches = (yield* store.listWatches()).filter(
          (watch) => watch.remote?.environmentId === input.environmentId,
        );
        // Logged, not woken for: the watch picks up again on its own once the machine answers.
        const told = new Set<BotId>();
        for (const watch of watches) {
          if (told.has(watch.botId)) continue;
          told.add(watch.botId);
          yield* store.logAction(
            watch.botId,
            `Cannot follow sessions on ${input.machine} for now (${input.reason}). Watching picks up again once it is back.`,
          );
        }
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not tell bots a linked machine stopped answering", { cause }),
        ),
      ),
    );

  const describeSession = (threadId: ThreadId) =>
    threads
      .getThreadShell(threadId)
      .pipe(Effect.mapError((cause) => botError("Could not read that thread.", undefined, cause)));

  const projectName = (projectId: ProjectId) =>
    Option.match(projects, {
      onNone: () => Effect.succeed(String(projectId)),
      onSome: (service) =>
        service.getById(projectId).pipe(
          Effect.map((project) =>
            Option.match(project, { onNone: () => String(projectId), onSome: (p) => p.title }),
          ),
          Effect.orElseSucceed(() => String(projectId)),
        ),
    });

  /** "Fix login" in acme, for the activity log people read: no thread id or model slug. */
  const describeForLog = Effect.fnUntraced(function* (shell: OrchestrationV2ThreadShell) {
    return `"${shell.title}" in ${yield* projectName(shell.projectId)}`;
  });

  /**
   * A message a bot's tools put in another thread: its launch, recorded as a watched session
   * when it opened an agent-made top-level thread, or a follow-up. Either is logged.
   */
  const noteBotSend = Effect.fn("BotService.noteBotSend")(function* (
    botId: BotId,
    message: OrchestrationV2ConversationMessage,
  ) {
    forgetOldSends();
    const shell = yield* describeSession(message.threadId);
    if (shell === null) return;
    const launched =
      shell.createdBy === "agent" &&
      shell.lineage.parentThreadId === null &&
      // Its opening prompt, not a later follow-up to a thread someone else started.
      Math.abs(
        DateTime.toEpochMillis(message.createdAt) - DateTime.toEpochMillis(shell.createdAt),
      ) <= LAUNCH_MESSAGE_WINDOW_MS;
    const described = yield* describeForLog(shell);
    yield* store.logAction(
      botId,
      launched ? `Started the session ${described}.` : `Sent a follow-up to ${described}.`,
    );
    if (launched) {
      // Watched from the start: the bot is woken when it finishes without having to ask.
      yield* store.recordSession(botId, {
        threadId: shell.id,
        projectId: shell.projectId,
        title: shell.title,
        watching: true,
      });
      yield* reloadIndex;
    }
    // So a user writing in the session after this reads as taking it over from the bot.
    yield* watchLock.withPermits(1)(
      Effect.gen(function* () {
        const watch = (yield* Ref.get(index)).watches
          .get(message.threadId)
          ?.find((candidate) => candidate.botId === botId);
        if (watch === undefined) return;
        yield* store.setWakeKeys(
          botId,
          message.threadId,
          rememberWakeKeys(watch.recentWakeKeys, [botSentKey(message.id)]),
        );
        yield* store.touchWatch(botId, message.threadId);
        yield* reloadIndex;
      }),
    );
  });

  const logSessionStop: BotService["Service"]["logSessionStop"] = Effect.fn(
    "BotService.logSessionStop",
  )(function* (input) {
    const botId = (yield* Ref.get(index)).botThreads.get(input.botThreadId);
    if (botId === undefined) return;
    const shell = yield* describeSession(input.threadId).pipe(Effect.orElseSucceed(() => null));
    if (shell === null) return;
    yield* store
      .logAction(botId, `Stopped the session ${yield* describeForLog(shell)}.`)
      .pipe(Effect.ignore);
  });

  const noteSessionRead: BotService["Service"]["noteSessionRead"] = Effect.fn(
    "BotService.noteSessionRead",
  )(
    function* (input) {
      const botId = (yield* Ref.get(index)).botThreads.get(input.botThreadId);
      if (botId !== undefined) yield* store.touchWatch(botId, input.threadId);
    },
    Effect.ignore({ log: true }),
  );

  const session: BotService["Service"]["session"] = (botId, threadId) =>
    store.getSession(botId, threadId);

  const saveThreadFiles: BotService["Service"]["saveThreadFiles"] = Effect.fn(
    "BotService.saveThreadFiles",
  )(function* (input) {
    const listed = yield* store.getSession(input.bot.id, input.threadId);
    if (listed === null || listed.environmentId !== undefined)
      return yield* botError(
        "Only a session you started or watch here can be read. Use `bot_watch_thread` first.",
        input.bot.id,
      );
    yield* store.touchWatch(input.bot.id, input.threadId);
    const records = yield* threads
      .getThreadRecords(input.threadId, ["messages"])
      .pipe(
        Effect.mapError((cause) => botError("Could not read that thread.", input.bot.id, cause)),
      );
    const wanted = input.names === undefined ? null : new Set(input.names);
    const attachments = records.messages
      .flatMap((message) => message.attachments)
      .filter((attachment) => wanted === null || wanted.has(attachment.name));
    if (attachments.length === 0)
      return yield* botError(
        wanted === null
          ? "That thread has no attached files. Generated images and workspace files are paths in `t3_thread_read`; copy those with your file tools."
          : "No attached file in that thread has those names.",
        input.bot.id,
      );
    const folder = path.join(
      store.artifactsFolderFor(input.bot.id),
      `from-${toSafeThreadAttachmentSegment(input.threadId) ?? "session"}`,
    );
    const ioError = (cause: unknown) =>
      botError("Could not save the files into your artifacts.", input.bot.id, cause);
    yield* fileSystem.makeDirectory(folder, { recursive: true }).pipe(Effect.mapError(ioError));
    const taken = new Set<string>();
    return yield* Effect.forEach(attachments, (attachment) =>
      Effect.gen(function* () {
        const source = resolveAttachmentPath({
          attachmentsDir: config.attachmentsDir,
          attachment,
        });
        if (source === null) return yield* botError(`${attachment.name} is not saved here.`);
        const base = path.basename(attachment.name);
        let name = base;
        for (let copy = 2; taken.has(name); copy += 1) name = `${copy}-${base}`;
        taken.add(name);
        const target = path.join(folder, name);
        yield* fileSystem.copyFile(source, target).pipe(Effect.mapError(ioError));
        return { name, path: target };
      }),
    );
  });

  const applyWatch = Effect.fn("BotService.applyWatch")(function* (
    input: Parameters<BotService["Service"]["watchThread"]>[0],
  ) {
    if (input.threadId === input.bot.threadId)
      return yield* botError("A bot cannot watch its own thread.", input.bot.id);
    const goal = input.goal === undefined ? undefined : input.goal?.trim() || null;
    // A thread that already finished is not news, unless a new goal makes its state worth checking.
    const checkNow = input.watching && typeof goal === "string";
    const seenNow = (wakes: ReadonlyArray<BotSessionWake>) =>
      !input.watching
        ? null
        : wakes.filter((wake) => !checkNow || !isActionableWake(wake)).map((wake) => wake.key);
    const listed = yield* store.getSession(input.bot.id, input.threadId);
    // A session on a linked machine stops being watched here, reachable or not.
    if (!input.watching && listed !== null && listed.environmentId !== undefined) {
      const {
        goal: _goal,
        followUpsToday: _followUps,
        startedByBot: _started,
        watchEnded: _ended,
        ...session
      } = {
        ...listed,
        watching: false,
      };
      yield* store.setWatching(input.bot.id, session, null, goal);
      yield* reloadIndex;
      return session;
    }
    const remote = input.remote;
    if (remote !== undefined) {
      const session = {
        threadId: input.threadId,
        projectId: remote.projectId,
        title: remote.title,
        watching: input.watching,
        environmentId: remote.environmentId,
        machine: remote.machine,
      };
      yield* store.setWatching(
        input.bot.id,
        { ...session, startedByBot: remote.startedByBot === true },
        seenNow(remoteSessionWakes(remote.read)),
        goal,
      );
      if (remote.startedByBot === true)
        yield* store.logAction(
          input.bot.id,
          `Started the session "${remote.title}" on ${remote.machine}.`,
        );
      yield* reloadIndex;
      if (checkNow)
        yield* remoteSessionRead({
          environmentId: remote.environmentId,
          machine: remote.machine,
          read: remote.read,
        });
      return { ...session, startedAt: remote.read.thread.createdAt };
    }
    const shell = yield* describeSession(input.threadId);
    if (shell === null) return yield* botError("No thread on this machine has that id.");
    const session = {
      threadId: shell.id,
      projectId: shell.projectId,
      title: shell.title,
      watching: input.watching,
    };
    yield* store.setWatching(
      input.bot.id,
      session,
      seenNow([botSessionWake(shell)].filter((wake) => wake !== null)),
      goal,
    );
    yield* reloadIndex;
    if (checkNow) yield* checkWatchedThread(shell.id);
    return { ...session, startedAt: DateTime.formatIso(shell.createdAt) };
  });

  const watchThread: BotService["Service"]["watchThread"] = Effect.fn("BotService.watchThread")(
    function* (input) {
      const listed = yield* store.getSession(input.bot.id, input.threadId);
      if (input.watching || listed === null || !listed.watching || input.userAsked === true)
        return yield* applyWatch(input);
      // The bot only lets go until the session gets new work, so a later finish, such as one the
      // user starts, still reaches it. Only the user ends a watch for good.
      yield* store.endWatch(input.bot.id, input.threadId, "bot");
      yield* reloadIndex;
      const where = listed.machine === undefined ? "" : ` on ${listed.machine}`;
      yield* store.logAction(
        input.bot.id,
        `Stopped watching "${listed.title}"${where} until it gets new work.`,
      );
      const {
        goal: _goal,
        followUpsToday: _followUps,
        startedByBot: _started,
        watchEnded: _ended,
        ...session
      } = { ...listed, watching: false };
      // The bot lets go of a watch with a goal once it sees the goal met, as its wake text asks.
      if (listed.goal !== null) {
        const runId = (yield* threads
          .getThreadShell(input.bot.threadId)
          .pipe(Effect.orElseSucceed(() => null)))?.activeRunId;
        if (runId != null) {
          yield* store
            .setNotice(input.bot.id, runId, {
              _tag: "goal_met",
              threadId: session.threadId,
              title: session.title,
            })
            .pipe(Effect.ignore);
        }
      }
      return session;
    },
  );

  const setWatch: BotService["Service"]["setWatch"] = Effect.fn("BotService.setWatch")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      yield* applyWatch({ bot, ...input });
      return { bot: yield* withThreadState(yield* requireBot(bot.id)) };
    },
  );

  const stopWatching: BotService["Service"]["stopWatching"] = Effect.fn("BotService.stopWatching")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      const session = yield* store.getSession(bot.id, input.threadId);
      if (session === null) return yield* botError("That session is not listed.", bot.id);
      yield* store.setWatching(bot.id, { ...session, watching: false }, null);
      yield* reloadIndex;
      const updated = yield* requireBot(bot.id);
      return { bot: yield* withThreadState(updated) };
    },
  );

  // Tags being answered, by the run each started. In memory: a restart picks up those in threads
  // here, and loses the answer to one in a linked machine's thread.
  const tagRuns = new Map<
    RunId,
    { readonly botId: BotId; readonly target: BotTagTarget; replied: boolean }
  >();

  /** At the tag's run end: its reply is the answer, unless the bot already gave one. */
  const settleTag =
    (bot: Bot, runId: RunId) =>
    (result: {
      readonly run: OrchestrationV2Run | null;
      readonly quietReason: string | null;
    }): Effect.Effect<void> =>
      Effect.gen(function* () {
        const tag = tagRuns.get(runId);
        tagRuns.delete(runId);
        if (tag === undefined || tag.replied) return;
        const run = result.run;
        if (run !== null && run.status === "completed") {
          const reply = result.quietReason === null ? yield* runReply(bot, run) : "";
          return yield* tag.target.reply(reply === "" ? null : clipAnswer(reply), "answered");
        }
        yield* tag.target.reply(
          `${bot.name} could not answer: its run ended as ${run?.status ?? "unknown"}.`,
          "failed",
        );
      }).pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not post a tagged bot's answer", { botId: bot.id, cause }),
        ),
      );

  const wakeForTag: BotService["Service"]["wakeForTag"] = Effect.fn("BotService.wakeForTag")(
    function* (input) {
      yield* requireEnabled;
      const { bot } = input;
      if (bot.paused) return yield* botError(`${bot.name} is paused.`, bot.id);
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const sent = yield* threads
        .sendToThread({
          projectId: bot.projectId,
          commandId: CommandId.make(`bot-tag:${id}`),
          threadId: bot.threadId,
          messageId: MessageId.make(`${BOT_TAG_WAKE_MESSAGE_ID_PREFIX}${id}`),
          text: tagPrompt({ thread: input.thread, text: input.text }),
          attachments: [],
          mode: "queue",
          ...unattendedRunContext(bot),
          createdBy: "agent",
          creationSource: "server",
        })
        .pipe(Effect.mapError((cause) => botError(`Could not wake ${bot.name}.`, bot.id, cause)));
      tagRuns.set(sent.run.id, { botId: bot.id, target: input.target, replied: false });
      const activityId = yield* store.startActivity({
        botId: bot.id,
        trigger: "tag",
        runId: sent.run.id,
        about: input.thread.title,
        ...(input.thread.machine === undefined
          ? { tagThreadId: ThreadId.make(input.thread.threadId) }
          : {}),
      });
      yield* watchUnattendedRun({
        store,
        threads,
        bot,
        activityId,
        runId: sent.run.id,
        label: `Tagged in "${input.thread.title}".`,
        answer: settleTag(bot, sent.run.id),
      }).pipe(Effect.forkIn(serviceScope));
    },
  );

  const replyInThread: BotService["Service"]["replyInThread"] = Effect.fn(
    "BotService.replyInThread",
  )(function* (input) {
    const runId = (yield* threads
      .getThreadShell(input.bot.threadId)
      .pipe(Effect.orElseSucceed(() => null)))?.activeRunId;
    const tag = runId == null ? undefined : tagRuns.get(runId);
    if (tag === undefined || tag.botId !== input.bot.id)
      return yield* botError(
        "Only a turn started by a tag answers in another thread. Reply here instead.",
        input.bot.id,
      );
    if (input.send !== undefined) yield* tag.target.send(input.send);
    if (input.watch === true) yield* tag.target.watch(input.goal?.trim() || null);
    tag.replied = true;
    yield* tag.target.reply(input.text, "answered");
  });

  const postThreadNote: BotService["Service"]["postThreadNote"] = Effect.fn(
    "BotService.postThreadNote",
  )(function* (input) {
    if ((yield* describeSession(input.threadId)) === null)
      return yield* botError("No thread on this machine has that id.");
    if (input.author === "user") {
      if (input.text === null) return yield* botError("A tag needs the user's words.");
      return {
        noteId: yield* store.addThreadNote({
          threadId: input.threadId,
          bot: input.bot,
          author: "user",
          text: input.text,
          status: "waiting",
        }),
      };
    }
    const noteId =
      input.text === null
        ? null
        : yield* store.addThreadNote({
            threadId: input.threadId,
            bot: input.bot,
            author: "bot",
            text: input.text,
          });
    yield* store.settleThreadTags({
      threadId: input.threadId,
      bot: input.bot,
      status: input.outcome ?? "answered",
    });
    return { noteId };
  });

  const sendInThread = Effect.fn("BotService.sendInThread")(
    function* (
      input: { readonly threadId: ThreadId; readonly projectId: ProjectId; readonly text: string },
      sender:
        | { readonly senderThreadId: ThreadId }
        | { readonly linkedSender: OrchestrationV2LinkedSender },
    ) {
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      yield* ThreadMessageIntake.sendToThread({
        projectId: input.projectId,
        commandId: CommandId.make(`bot-tag-send:${id}`),
        threadId: input.threadId,
        messageId: MessageId.make(`bot-tag-send:${id}`),
        ...sender,
        text: input.text,
        attachments: [],
        mode: "auto",
        createdBy: "agent",
        creationSource: "mcp",
      }).pipe(Effect.provideContext(intakeContext));
    },
    Effect.mapError((cause) => botError("Could not send that to the session.", undefined, cause)),
  );

  /** Where the answer to a tag in a thread on this machine goes. */
  const tagTargetHere = (
    bot: Pick<Bot, "id" | "name" | "pet" | "threadId">,
    shell: Pick<OrchestrationV2ThreadShell, "id" | "projectId">,
  ): BotTagTarget => {
    const guest = { name: bot.name, pet: bot.pet };
    return {
      reply: (text, outcome) =>
        postThreadNote({ threadId: shell.id, bot: guest, author: "bot", text, outcome }).pipe(
          Effect.asVoid,
        ),
      send: (text) =>
        sendInThread(
          { threadId: shell.id, projectId: shell.projectId, text },
          { senderThreadId: bot.threadId },
        ),
      watch: (goal) =>
        requireBot(bot.id).pipe(
          Effect.flatMap((current) =>
            applyWatch({
              bot: current,
              threadId: shell.id,
              watching: true,
              ...(goal === null ? {} : { goal }),
            }),
          ),
          Effect.asVoid,
        ),
    };
  };

  const tag: BotService["Service"]["tag"] = Effect.fn("BotService.tag")(function* (input) {
    yield* requireEnabled;
    const bot = yield* find(input.bot);
    if (bot === null) return yield* botError(`No bot on this machine is named ${input.bot}.`);
    if (bot.threadId === input.threadId)
      return yield* botError(`${bot.name} already reads this chat.`, bot.id);
    const shell = yield* describeSession(input.threadId);
    if (shell === null) return yield* botError("No thread on this machine has that id.");
    const guest = { name: bot.name, pet: bot.pet };
    const noteId = yield* store.addThreadNote({
      threadId: shell.id,
      bot: guest,
      author: "user",
      text: input.text,
      status: "waiting",
    });
    yield* wakeForTag({
      bot,
      thread: { threadId: shell.id, title: shell.title },
      text: input.text,
      target: tagTargetHere(bot, shell),
    }).pipe(
      Effect.tapError(() =>
        store.settleThreadTags({ threadId: shell.id, bot: guest, status: "failed" }),
      ),
    );
    return { noteId };
  });

  const describeTaggedThread: BotService["Service"]["describeTaggedThread"] = Effect.fn(
    "BotService.describeTaggedThread",
  )(function* (threadId) {
    const shell = yield* describeSession(threadId);
    if (shell === null) return yield* botError("No thread on this machine has that id.");
    const { messages } = yield* threads
      .getThreadRecords(threadId, ["messages"], { messageRoles: ["user", "assistant"] })
      .pipe(Effect.mapError((cause) => botError("Could not read that thread.", undefined, cause)));
    return { title: shell.title, excerpt: threadExcerpt(messages) };
  });

  const sendFromLinkedBot: BotService["Service"]["sendFromLinkedBot"] = Effect.fn(
    "BotService.sendFromLinkedBot",
  )(function* (input) {
    const shell = yield* describeSession(input.threadId);
    if (shell === null) return yield* botError("No thread on this machine has that id.");
    yield* sendInThread(
      { threadId: shell.id, projectId: shell.projectId, text: input.text },
      { linkedSender: input.sender },
    );
  });

  const subscribeThreadNotes: BotService["Service"]["subscribeThreadNotes"] = (input) =>
    store.subscribeThreadNotes(input.threadId);

  // Threads here that linked machines' bots watch, so their events are checked for those bots.
  const linkedWatched = yield* Ref.make<ReadonlySet<ThreadId>>(new Set());
  const reloadLinkedWatched = store.listThreadWatchers().pipe(
    Effect.flatMap((watchers) =>
      Ref.set(linkedWatched, new Set(watchers.map((watcher) => watcher.threadId))),
    ),
    Effect.catch((cause) => Effect.logWarning("Could not read linked watchers", { cause })),
  );
  const linkedWakesPubSub = yield* PubSub.unbounded<EnvironmentId>();

  const watchForLinkedBot: BotService["Service"]["watchForLinkedBot"] = Effect.fn(
    "BotService.watchForLinkedBot",
  )(function* (input) {
    const shell = yield* describeSession(input.threadId);
    if (shell === null) return yield* botError("No thread on this machine has that id.");
    // Its state now is not news: only what changes from here wakes the bot.
    yield* store.putThreadWatcher({
      ...input,
      recentWakeKeys: [botSessionWake(shell)?.key].filter((key) => key !== undefined),
    });
    yield* reloadLinkedWatched;
  });

  const stopThreadWatcher: BotService["Service"]["stopThreadWatcher"] = Effect.fn(
    "BotService.stopThreadWatcher",
  )(function* (input) {
    yield* store.removeThreadWatcher(input.threadId, input.watcherId);
    yield* reloadLinkedWatched;
    return yield* store.listThreadNotes(input.threadId);
  });

  /** Tells each linked machine's bot watching the thread what changed; a run's end ends it. */
  const checkLinkedWatchers = (threadId: ThreadId, signal?: WatchSignal) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const watchers = yield* store.listThreadWatchers(threadId);
        if (watchers.length === 0) return;
        const shell = yield* threads.getThreadShell(threadId);
        if (shell === null) return;
        const aside = setAsideWake(shell);
        const candidates = [
          ...(aside === null ? [] : [aside]),
          ...sessionCandidates(shell, signal),
        ];
        const keys = candidates.map((wake) => wake.key);
        for (const watcher of watchers) {
          const fresh = freshWakes(candidates, watcher.recentWakeKeys);
          if (fresh.length === 0) continue;
          yield* store.queueLinkedWake({
            watcher,
            wakeKeys: rememberWakeKeys(watcher.recentWakeKeys, keys),
            endsWatch: fresh.some(endsLinkedWatch),
            wake: {
              _tag: "wake",
              botName: watcher.bot.name,
              threadId,
              title: shell.title,
              text: linkedWatchWakeText({
                session: { threadId, title: shell.title },
                wakes: yield* withSessionText(shell, fresh),
                goal: watcher.goal,
              }),
            },
          });
          yield* PubSub.publish(linkedWakesPubSub, watcher.environmentId);
        }
        yield* reloadLinkedWatched;
      }).pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not check a thread linked machines' bots watch", { cause }),
        ),
      ),
    );

  const receiveLinkedWake: BotService["Service"]["receiveLinkedWake"] = Effect.fn(
    "BotService.receiveLinkedWake",
  )(function* (input) {
    const bot = yield* find(input.to);
    if (bot === null) return yield* botError(`No bot on this machine is named ${input.to}.`);
    const { id } = input;
    if (id !== undefined && !(yield* store.claimLinkedWake(id))) return;
    const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
    if (refusal !== null) return yield* skipWake(bot, refusal).pipe(Effect.asVoid);
    yield* sendWake(bot, `On ${input.machine}: ${input.text}`, {
      source: updateSource("session", input.machine),
    }).pipe(Effect.tapError(() => (id === undefined ? Effect.void : store.releaseLinkedWake(id))));
  });

  const receiveRemoteTag: BotService["Service"]["receiveRemoteTag"] = Effect.fn(
    "BotService.receiveRemoteTag",
  )(function* (input) {
    const bot = yield* find(input.to);
    if (bot === null) return yield* botError(`No bot on this machine is named ${input.to}.`);
    const request: RemoteRequest = {
      id: yield* random.uuidV4().pipe(Effect.orDie),
      owner: input.owner,
      from: { name: "the user", machine: input.thread.machine ?? "a linked machine" },
      answer: yield* Deferred.make<RemoteBotAnswer>(),
    };
    // The thread's machine acts on these once it collects the answer.
    let send: string | undefined;
    let watch: { readonly goal: string | null } | undefined;
    const target: BotTagTarget = {
      reply: (text, outcome) =>
        Deferred.succeed(request.answer, {
          text: text ?? "",
          attachments: [],
          tag: {
            failed: outcome === "failed",
            ...(send === undefined ? {} : { send }),
            ...(watch === undefined ? {} : { watch }),
          },
        }).pipe(
          Effect.andThen(
            Effect.sleep(REMOTE_ANSWER_KEPT).pipe(
              Effect.andThen(Effect.sync(() => remoteRequests.delete(request.id))),
              Effect.forkIn(serviceScope),
            ),
          ),
          Effect.asVoid,
        ),
      send: (text) =>
        Effect.sync(() => {
          send = text;
        }),
      watch: (goal) =>
        Effect.sync(() => {
          watch = { goal };
        }),
    };
    yield* wakeForTag({ bot, thread: input.thread, text: input.text, target });
    remoteRequests.set(request.id, request);
    return { bot, requestId: request.id };
  });

  // The run each bot started last, as a run's updates repeat.
  const startedRuns = new Map<BotId, RunId>();
  // Message updates repeat; each message is handled once. Bounded, as only recent ones repeat.
  const seenBotSends = new Set<string>();
  const forgetOldSends = () => {
    if (seenBotSends.size > SEEN_MESSAGES_KEPT) seenBotSends.clear();
  };
  const followPullRequestWake = Effect.fn("BotService.followPullRequestWake")(function* (
    botId: BotId,
    runId: RunId,
  ) {
    forgetOldSends();
    const bot = yield* store.get(botId);
    if (bot === null) return;
    const activityId = yield* store.startActivity({ botId, trigger: "pr", runId });
    yield* watchUnattendedRun({ store, threads, bot, activityId, runId }).pipe(
      Effect.forkIn(serviceScope),
    );
  });

  // A delegate's result wakes the bot in a new run. When the run that delegated was one nobody
  // watched, so is this one: it is logged and may stay quiet, as that run could.
  const followDelegateWake = Effect.fn("BotService.followDelegateWake")(function* (
    botId: BotId,
    runId: RunId,
    parentRunId: RunId,
  ) {
    forgetOldSends();
    // Joined at once, so the request's run ending now sees this one coming.
    const tracker = joinAnswer(botId, runId, (open) => open.runIds.has(parentRunId));
    if (tracker === undefined && !(yield* store.isUnattendedRun(botId, parentRunId))) return;
    const bot = yield* store.get(botId);
    if (bot === null) return;
    const activityId = yield* store.startActivity({
      botId,
      trigger: "task",
      runId,
      ...(typeof tracker?.asker === "string" ? { answerToBotId: tracker.asker } : {}),
    });
    tracker?.activityIds.push(activityId);
    yield* watchUnattendedRun({
      store,
      threads,
      bot,
      activityId,
      runId,
      ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, true) }),
    }).pipe(Effect.forkIn(serviceScope));
  });

  yield* reloadIndex;
  yield* reloadLinkedWatched;

  // The bot is looked up at each read, so a chat opened before the index has its new bot follows.
  const subscribeHiddenRuns: BotService["Service"]["subscribeHiddenRuns"] = (input) => {
    const botOfThread = Ref.get(index).pipe(
      Effect.map((current) => current.botThreads.get(input.threadId)),
    );
    const read = botOfThread.pipe(
      Effect.flatMap((botId) =>
        botId === undefined
          ? Effect.succeed({ whole: [], prompts: [] })
          : store.listHiddenRuns(botId),
      ),
    );
    return Stream.concat(
      Stream.fromEffect(read),
      store.hiddenRunChanges.pipe(
        Stream.filterEffect((changed) =>
          botOfThread.pipe(Effect.map((botId) => botId === changed)),
        ),
        Stream.mapEffect(() => read),
      ),
    );
  };
  yield* store.changes.pipe(
    Stream.runForEach(() => reloadIndex),
    Effect.forkIn(serviceScope),
  );
  yield* Stream.runForEach(threads.streamDomainEvents, (event) =>
    Effect.gen(function* () {
      const current = yield* Ref.get(index);
      if (event.type === "message.updated" && event.payload.delegatedCompletion !== undefined) {
        const botId = current.botThreads.get(event.threadId);
        const runId = event.payload.runId;
        if (botId === undefined || runId === null || seenBotSends.has(event.payload.id)) return;
        seenBotSends.add(event.payload.id);
        yield* followDelegateWake(botId, runId, event.payload.delegatedCompletion.parentRunId);
        return;
      }
      if (event.type === "message.updated" && isPullRequestWake(event.payload)) {
        const botId = current.botThreads.get(event.threadId);
        const runId = event.payload.runId;
        if (botId === undefined || runId === null || seenBotSends.has(event.payload.id)) return;
        seenBotSends.add(event.payload.id);
        yield* followPullRequestWake(botId, runId);
        return;
      }
      if (event.type === "message.updated" && event.payload.role === "assistant") {
        const replier = current.botThreads.get(event.threadId);
        if (replier !== undefined && !event.payload.streaming)
          yield* noteReply(replier, event.payload);
        return;
      }
      if (event.type === "message.updated") {
        const sender = event.payload.senderThreadId;
        const botId = sender === undefined ? undefined : current.botThreads.get(sender);
        if (
          botId !== undefined &&
          event.payload.role === "user" &&
          !current.botThreads.has(event.threadId)
        ) {
          if (seenBotSends.has(event.payload.id)) return;
          seenBotSends.add(event.payload.id);
          yield* noteBotSend(botId, event.payload);
          return;
        }
        const ownBot = current.botThreads.get(event.threadId);
        if (ownBot !== undefined && isUserWritten(event.payload)) {
          yield* store.noteUserReply(ownBot).pipe(Effect.ignore({ log: true }));
          if (saysThanks(event.payload.text)) {
            yield* store.noteThanks(ownBot, event.payload.id);
            return;
          }
        }
        if (isUserWritten(event.payload)) {
          yield* reviveWatches(event.threadId, "new-work");
          if ((yield* Ref.get(index)).watches.has(event.threadId))
            yield* checkWatchedThread(event.threadId, { userMessage: event.payload });
        }
        if (isUserWritten(event.payload) && (yield* Ref.get(linkedWatched)).has(event.threadId)) {
          yield* checkLinkedWatchers(event.threadId, { userMessage: event.payload });
        }
        return;
      }
      if (event.type === "turn-item.updated" && current.watches.has(event.threadId)) {
        yield* noteSessionStep(event.threadId, event.payload);
        const said = sentToUserWake(event.payload);
        if (said !== null) yield* checkWatchedThread(event.threadId, { wake: said });
      }
      if (event.type === "turn-item.updated" && event.payload.type === "run_interrupt_request") {
        if (event.payload.runId === null) return;
        if (stoppers.size > STOPPERS_KEPT) stoppers.clear();
        stoppers.set(event.payload.runId, runStopper(event.payload.message));
        return;
      }
      if (event.type === "turn-item.updated" && event.payload.type === "command_execution") {
        const item = event.payload;
        if (
          (item.status === "completed" || item.status === "failed") &&
          item.monitor !== true &&
          commandIndicatesFailure(item)
        )
          yield* noteCommandFailure(event.threadId, item);
        return;
      }
      if (event.type === "run.updated") {
        const asked = answerTrackers.get(event.payload.id);
        if (
          asked !== undefined &&
          typeof asked.asker === "string" &&
          STARTED_RUN_STATUSES.has(event.payload.status)
        )
          yield* callAnswering(asked.asker, asked.receiver.name);
        if (STARTED_RUN_STATUSES.has(event.payload.status)) {
          yield* reviveWatches(event.threadId, "new-work");
          // The user's message starts a run too, so this also covers them writing.
          const starter = current.botThreads.get(event.threadId);
          if (starter !== undefined && startedRuns.get(starter) !== event.payload.id) {
            startedRuns.set(starter, event.payload.id);
            yield* store.clearReplyChoices(starter, event.payload.id);
          }
        }
        if (current.watches.has(event.threadId)) yield* checkWatchedThread(event.threadId);
        if ((yield* Ref.get(linkedWatched)).has(event.threadId))
          yield* checkLinkedWatchers(event.threadId);
        if (TERMINAL_RUN_STATUSES.has(event.payload.status)) {
          yield* noteForWatchAll(event.threadId);
          yield* endSessionSteps(event.threadId);
        }
        return;
      }
      if (event.type === "runtime-request.updated" && current.botThreads.has(event.threadId))
        yield* PubSub.publish(outsideChanges, undefined);
      const opensRequest =
        (event.type === "runtime-request.updated" && event.payload.status === "pending") ||
        // A secret card is a turn item, not a runtime request.
        (event.type === "turn-item.updated" &&
          event.payload.type === "secret_request" &&
          event.payload.secretStatus === "pending");
      // Archiving, settling or deleting ends the watch there quietly; undoing it brings it back.
      if (
        (event.type === "thread.unarchived" || event.type === "thread.unsettled") &&
        (yield* reviveWatches(
          event.threadId,
          event.type === "thread.unarchived" ? "unarchived" : "unsettled",
        ))
      ) {
        yield* checkWatchedThread(event.threadId);
      }
      if (
        (event.type === "runtime-request.updated" ||
          (event.type === "turn-item.updated" && event.payload.type === "secret_request") ||
          event.type === "thread.archived" ||
          event.type === "thread.settled" ||
          event.type === "thread.deleted") &&
        current.watches.has(event.threadId)
      ) {
        yield* checkWatchedThread(event.threadId);
      }
      if (
        (event.type === "runtime-request.updated" ||
          (event.type === "turn-item.updated" && event.payload.type === "secret_request") ||
          event.type === "thread.archived" ||
          event.type === "thread.settled" ||
          event.type === "thread.snoozed") &&
        (yield* Ref.get(linkedWatched)).has(event.threadId)
      ) {
        yield* checkLinkedWatchers(event.threadId);
      }
      if (opensRequest) yield* noteForWatchAll(event.threadId);
    }).pipe(
      Effect.catch((cause) => Effect.logWarning("Could not follow a bot session", { cause })),
    ),
  ).pipe(Effect.ignoreCause({ log: true }), Effect.forkIn(serviceScope));
  yield* sweepNotices.pipe(
    Effect.repeat(Schedule.spaced(NOTICE_SWEEP)),
    Effect.delay(NOTICE_SWEEP),
    Effect.forkIn(serviceScope),
  );
  // Ends watches of threads that went idle; any transition missed meanwhile wakes as it would.
  yield* Effect.gen(function* () {
    yield* Effect.forEach(
      [...(yield* Ref.get(index)).watches.keys()],
      (threadId) => checkWatchedThread(threadId),
      { discard: true },
    );
  }).pipe(
    Effect.repeat(Schedule.spaced(WATCH_SWEEP)),
    Effect.delay(WATCH_SWEEP),
    Effect.forkIn(serviceScope),
  );
  // Held-back wakes here go through soon after the bot can take them; `RemoteBots` reads the
  // ones on linked machines.
  yield* Effect.gen(function* () {
    const watches = yield* store.listWatches();
    const current = new Set(watches.map(watchKey));
    for (const key of deferred) if (!current.has(key)) deferred.delete(key);
    for (const watch of watches) {
      if (watch.remote !== null || !deferred.has(watchKey(watch))) continue;
      if (yield* canWakeNow(watch)) yield* checkWatchedThread(watch.threadId);
    }
    // A copy: a flush that fails puts its bot back.
    yield* Effect.forEach([...watchAllHeld], (botId) => flushWatchAll(botId), { discard: true });
  }).pipe(
    Effect.catch((cause) => Effect.logWarning("Could not retry held-back bot wakes", { cause })),
    Effect.repeat(Schedule.spaced(WATCH_RETRY)),
    Effect.delay(WATCH_RETRY),
    Effect.forkIn(serviceScope),
  );
  // Transitions while the server was down wake the bot now; the stored key keeps them single.
  // Watches kept here for linked machines' bots catch up the same way.
  yield* Effect.gen(function* () {
    for (const threadId of (yield* Ref.get(index)).watches.keys())
      yield* checkWatchedThread(threadId);
    for (const threadId of yield* Ref.get(linkedWatched)) yield* checkLinkedWatchers(threadId);
  }).pipe(Effect.forkIn(serviceScope));
  const listMemory: BotService["Service"]["listMemory"] = Effect.fn("BotService.listMemory")(
    function* (input) {
      return { notes: yield* store.listMemory(input.botId) };
    },
  );
  const addMemory: BotService["Service"]["addMemory"] = Effect.fn("BotService.addMemory")(
    function* (input) {
      return { note: yield* store.addMemory(input.botId, input.text) };
    },
  );
  const updateMemory: BotService["Service"]["updateMemory"] = Effect.fn("BotService.updateMemory")(
    function* (input) {
      return { note: yield* store.updateMemory(input.botId, input.noteId, input.text) };
    },
  );
  const deleteMemory: BotService["Service"]["deleteMemory"] = Effect.fn("BotService.deleteMemory")(
    function* (input) {
      return { notes: yield* store.deleteMemory(input.botId, input.noteId) };
    },
  );
  const listSkills: BotService["Service"]["listSkills"] = Effect.fn("BotService.listSkills")(
    function* (input) {
      return { skills: yield* store.listSkills(input.botId) };
    },
  );
  const deleteSkill: BotService["Service"]["deleteSkill"] = Effect.fn("BotService.deleteSkill")(
    function* (input) {
      return { skills: yield* store.deleteSkill(input.botId, input.name) };
    },
  );
  const useSkill: BotService["Service"]["useSkill"] = (input) =>
    store.useSkill(input.botId, input.name);

  /** The reasoning control of `selection`'s model, as its provider advertises it. */
  const reasoningControlFor = (selection: ModelSelection) =>
    Option.match(providerRegistry, {
      onNone: () => Effect.undefined,
      onSome: (registry) =>
        registry.getProviders.pipe(
          Effect.map((providers) => {
            const models =
              providers.find((provider) => provider.instanceId === selection.instanceId)?.models ??
              [];
            const wanted = selection.model.toLowerCase();
            const model =
              models.find((candidate) => candidate.slug === selection.model) ??
              models.find((candidate) =>
                candidate.aliases?.some((alias) => alias.toLowerCase() === wanted),
              );
            return reasoningControl(model?.capabilities?.optionDescriptors ?? []);
          }),
        ),
    });

  const setThreadModel = (bot: Bot, modelSelection: ModelSelection) =>
    random.uuidV4().pipe(
      Effect.orDie,
      Effect.flatMap((id) =>
        threads.dispatch({
          type: "thread.model-selection.set",
          commandId: CommandId.make(`bot-reasoning:${id}`),
          threadId: bot.threadId,
          modelSelection,
        }),
      ),
    );

  // The latest raise per bot: the chat's level before it, and the turn that carries it.
  const raises = new Map<
    BotId,
    { readonly from: string | undefined; readonly to: string; readonly runId: RunId }
  >();

  /** Once the turn a raise started ends, puts the chat back where it was, unless it changed since. */
  const lowerAfterRaise = Effect.fn("BotService.lowerAfterRaise")(
    function* (bot: Bot, runId: RunId) {
      yield* threads
        .waitForThread({
          projectId: bot.projectId,
          threadId: bot.threadId,
          runId,
          timeoutMs: RAISED_RUN_WAIT_MS,
        })
        .pipe(Effect.ignore);
      const raise = raises.get(bot.id);
      if (raise?.runId !== runId) return;
      raises.delete(bot.id);
      const shell = yield* threads.getThreadShell(bot.threadId);
      if (shell === null) return;
      const control = yield* reasoningControlFor(shell.modelSelection);
      if (control === undefined || pickedReasoning(shell.modelSelection, control) !== raise.to) {
        return;
      }
      yield* setThreadModel(bot, withReasoning(shell.modelSelection, control, raise.from));
    },
    (effect, bot) =>
      effect.pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not put the bot's reasoning back", { botId: bot.id, cause }),
        ),
      ),
  );

  const setReasoning: BotService["Service"]["setReasoning"] = Effect.fn("BotService.setReasoning")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      const shell = yield* threads
        .getThreadShell(bot.threadId)
        .pipe(Effect.mapError((cause) => botError("Could not read your chat.", bot.id, cause)));
      if (shell === null) return yield* botError("Your chat is gone.", bot.id);
      const selection = shell.modelSelection;
      // A routine run puts the chat's model back when it ends, so a change made now would not last.
      if (
        bot.routineModelSelection !== null &&
        modelSelectionsEqual(selection, bot.routineModelSelection)
      ) {
        return yield* botError(
          "This turn runs on your routine model. Change your reasoning in a turn with the user.",
          bot.id,
        );
      }
      const control = yield* reasoningControlFor(selection);
      if (control === undefined) {
        return yield* botError("Your model has no reasoning setting to change.", bot.id);
      }
      const before = pickedReasoning(selection, control);
      const level =
        input.level === "default" ? undefined : cappedReasoning(input.level, bot.reasoningLimit);
      const value = level === undefined ? undefined : reasoningChoice(control, level);
      if (level !== undefined && value === undefined) {
        return yield* botError(`Your model has no reasoning level at or under ${level}.`, bot.id);
      }
      const result = { level: value ?? "default", limit: bot.reasoningLimit };
      if (value === before) {
        // Asked again before the raised turn starts: that turn still carries the request on.
        const raise = raises.get(bot.id);
        const pending =
          raise !== undefined && raise.to === value && raise.runId !== shell.activeRunId;
        return { ...result, continuing: pending };
      }
      const aboveDefault =
        (reasoningRank(value) ?? 0) > (reasoningRank(defaultReasoning(control)) ?? 0);
      if (!aboveDefault || value === undefined) {
        // At or under the default it lasts until the bot changes it again.
        raises.delete(bot.id);
        yield* setThreadModel(bot, withReasoning(selection, control, value)).pipe(
          Effect.mapError((cause) => botError("Could not change your reasoning.", bot.id, cause)),
        );
        return { ...result, continuing: false };
      }
      // Above it, it lasts one turn that carries on the user's request, so it never stays up.
      const runId = shell.activeRunId;
      const audience = runId == null ? ("self" as const) : yield* runAudience(bot.threadId, runId);
      if (audience === "self") {
        return yield* botError(
          "Raise your reasoning only while you answer the user. This turn keeps its level.",
          bot.id,
        );
      }
      yield* setThreadModel(bot, withReasoning(selection, control, value)).pipe(
        Effect.mapError((cause) => botError("Could not change your reasoning.", bot.id, cause)),
      );
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const sent = yield* threads
        .sendToThread({
          projectId: bot.projectId,
          commandId: CommandId.make(`bot-reasoning-wake:${id}`),
          threadId: bot.threadId,
          messageId: MessageId.make(`${BOT_REASONING_WAKE_MESSAGE_ID_PREFIX}${id}`),
          text: `Your reasoning is now ${value} for this turn. Carry on with the user's request from where you stopped.`,
          attachments: [],
          mode: "queue",
          createdBy: "agent",
          creationSource: "server",
        })
        .pipe(
          Effect.mapError((cause) => botError("Could not start your next turn.", bot.id, cause)),
        );
      carriedRuns.set(sent.run.id, audience);
      // Only the newest few matter: their replies land within minutes.
      for (const stale of [...carriedRuns.keys()].slice(0, -CARRIED_RUNS_KEPT)) {
        carriedRuns.delete(stale);
      }
      // A raise within a raise still goes back to where the first one started.
      const ongoing = raises.get(bot.id);
      raises.set(bot.id, {
        from: ongoing !== undefined && ongoing.to === before ? ongoing.from : before,
        to: value,
        runId: sent.run.id,
      });
      yield* lowerAfterRaise(bot, sent.run.id).pipe(Effect.forkIn(serviceScope));
      return { ...result, continuing: true };
    },
  );

  /** Brings the chat's reasoning down to a lowered limit; the model's own default stays. */
  const holdReasoningUnderLimit = Effect.fn("BotService.holdReasoningUnderLimit")(
    function* (bot: Bot) {
      const shell = yield* threads.getThreadShell(bot.threadId);
      if (shell === null) return;
      const control = yield* reasoningControlFor(shell.modelSelection);
      if (control === undefined) return;
      const picked = pickedReasoning(shell.modelSelection, control);
      if ((reasoningRank(picked) ?? 0) <= (reasoningRank(bot.reasoningLimit) ?? 0)) return;
      yield* setThreadModel(
        bot,
        withReasoning(shell.modelSelection, control, reasoningChoice(control, bot.reasoningLimit)),
      );
    },
    (effect, bot) =>
      effect.pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not bring the bot's reasoning under its limit", {
            botId: bot.id,
            cause,
          }),
        ),
      ),
  );
  const listActivity: BotService["Service"]["listActivity"] = Effect.fn("BotService.listActivity")(
    function* (input) {
      return { entries: yield* store.listActivity(input.botId, input.limit ?? 100) };
    },
  );

  // Runs a restart left unfinished are followed again; their turns recover with the thread.
  yield* Effect.gen(function* () {
    for (const entry of yield* store.listRunningActivity()) {
      const runId = entry.runId;
      if (runId === null) continue;
      const bot = yield* store.get(entry.botId);
      if (bot === null) continue;
      const tracker =
        entry.answerToBotId === null
          ? undefined
          : // After a restart the ask is no longer known to be spoken, nor how deep it went.
            yield* openAnswer(bot, entry.answerToBotId, runId, entry.id, false, 1);
      const tagged = entry.tagThreadId === null ? null : yield* describeSession(entry.tagThreadId);
      if (tagged !== null) {
        const { notes } = yield* store.listThreadNotes(tagged.id);
        const replied = notes.some(
          (note) =>
            note.author === "bot" &&
            note.bot.name === bot.name &&
            note.bot.machine === undefined &&
            note.createdAt >= entry.startedAt,
        );
        tagRuns.set(runId, { botId: bot.id, target: tagTargetHere(bot, tagged), replied });
      }
      yield* watchUnattendedRun({
        store,
        threads,
        bot,
        activityId: entry.id,
        runId,
        ...(tracker !== undefined
          ? { answer: settleAnswer(tracker, false) }
          : tagged !== null
            ? { answer: settleTag(bot, runId) }
            : {}),
      }).pipe(Effect.forkIn(serviceScope));
    }
  }).pipe(
    Effect.catch((cause) => Effect.logWarning("Could not resume watching bot runs", { cause })),
  );

  // Morning briefs ride the shared scheduler tick; the hint skips the query until one is due.
  const briefsDue = DueHint.make();
  const quietHoursDue = DueHint.make();
  yield* store.changes.pipe(
    Stream.runForEach(() => Effect.andThen(briefsDue.invalidate, quietHoursDue.invalidate)),
    Effect.forkIn(serviceScope),
  );

  /** What every bot here left since `sinceMs`: its sessions' states, its own runs, goals, limits. */
  const nightEvents = Effect.fn("BotService.nightEvents")(function* (sinceMs: number) {
    const events: Array<NightEvent> = [];
    const seen = new Set<ThreadId>();
    const bots = yield* store.list();
    for (const bot of bots) {
      const night = (yield* store.listRunsSince(
        bot.id,
        DateTime.formatIso(DateTime.makeUnsafe(sinceMs)),
      )).filter((run) => run.trigger !== "brief");
      const replied = night.filter((run) => run.outcome === "replied").length;
      const failed = night.filter((run) => run.outcome === "failed").length;
      if (replied + failed > 0) events.push({ kind: "runs", bot: bot.name, replied, failed });
      for (const run of night) {
        if (run.notice?._tag === "goal_met") {
          events.push({ kind: "goal-met", bot: bot.name, title: run.notice.title });
        } else if (run.notice?._tag === "daily_limit") {
          events.push({ kind: "limit", bot: bot.name });
        }
      }
      for (const session of bot.sessions ?? []) {
        if (session.environmentId !== undefined || seen.has(session.threadId)) continue;
        seen.add(session.threadId);
        const shell = yield* threads
          .getThreadShell(session.threadId)
          .pipe(Effect.orElseSucceed(() => null));
        if (shell === null || DateTime.toEpochMillis(shell.updatedAt) < sinceMs) continue;
        const state =
          shell.pendingRuntimeRequest !== null
            ? "needs-you"
            : shell.activeRunId !== null
              ? "working"
              : shell.status === "completed"
                ? "finished"
                : shell.status === "failed" ||
                    shell.status === "interrupted" ||
                    shell.status === "cancelled"
                  ? "failed"
                  : null;
        if (state === null) continue;
        events.push({ kind: "session", bot: bot.name, title: shell.title, state });
      }
    }
    // A bot watching every session is not woken for one that just finished; the brief lists it.
    if (bots.some((bot) => bot.watchAll !== "off" && !bot.paused)) {
      const current = yield* Ref.get(index);
      const snapshot = yield* threads
        .getShellSnapshot({ location: "active" })
        .pipe(Effect.orElseSucceed(() => ({ threads: [] })));
      for (const shell of snapshot.threads) {
        if (
          seen.has(shell.id) ||
          current.watches.has(shell.id) ||
          !isNoticedSession(shell, current) ||
          shell.status !== "completed" ||
          shell.activeRunId !== null ||
          shell.latestRunCompletedAt == null ||
          DateTime.toEpochMillis(shell.latestRunCompletedAt) < sinceMs
        )
          continue;
        events.push({ kind: "finished", title: shell.title });
      }
    }
    const rank = (event: NightEvent) =>
      event.kind === "session"
        ? ["needs-you", "failed", "finished", "working"].indexOf(event.state)
        : event.kind === "runs"
          ? 5
          : event.kind === "finished"
            ? 3
            : 4;
    return events.toSorted((left, right) => rank(left) - rank(right));
  });

  // The brief each bot could not take yet, so its skip is logged once.
  const briefsHeld = new Map<BotId, number>();

  /** Sends the brief of `slotMs`; false when the bot cannot take it now, which leaves it due. */
  const sendMorningBrief = Effect.fn("BotService.sendMorningBrief")(function* (
    botId: BotId,
    slotMs: number,
    lastAtMs: number,
  ) {
    const bot = yield* store.get(botId);
    if (bot === null) return true;
    const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
    if (refusal !== null) {
      if (briefsHeld.get(botId) !== slotMs)
        yield* store.startActivity({ botId, trigger: "brief", runId: null, skipped: refusal });
      briefsHeld.set(botId, slotMs);
      return false;
    }
    briefsHeld.delete(botId);
    // Marked first, so a brief that fails to send is not retried every tick.
    yield* store.markMorningBriefSent(botId, DateTime.formatIso(DateTime.makeUnsafe(slotMs)));
    const sinceMs = morningBriefSinceMs(slotMs, lastAtMs);
    const period = sinceMs === lastAtMs ? "Since your last brief" : "Overnight";
    const events = yield* nightEvents(sinceMs);
    yield* sendWake(bot, morningBriefWakeText(events, period), {
      trigger: "brief",
      label: "Morning brief.",
      source: "brief",
    });
    return true;
  });

  const runDueBriefs = Effect.fn("BotService.runDueBriefs")(function* () {
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    if (yield* briefsDue.isIdle(nowMs)) return;
    const readVersion = yield* briefsDue.version;
    let nextAtMs = Number.POSITIVE_INFINITY;
    for (const { botId, brief, lastAtMs } of yield* store.listMorningBriefs()) {
      const dueAtMs = dueMorningBriefAt(brief, lastAtMs, nowMs);
      if (dueAtMs !== null) {
        const sent = yield* sendMorningBrief(botId, dueAtMs, lastAtMs).pipe(
          Effect.catch((cause) =>
            Effect.logWarning("Could not send a bot's morning brief", { botId, cause }).pipe(
              Effect.as(true),
            ),
          ),
        );
        if (!sent) nextAtMs = Math.min(nextAtMs, nowMs + BRIEF_RETRY_MS);
      }
      nextAtMs = Math.min(nextAtMs, nextMorningBriefAt(brief, nowMs) ?? Number.POSITIVE_INFINITY);
    }
    yield* briefsDue.record(readVersion, nextAtMs, nowMs);
  });
  const scheduler = yield* Scheduler.Scheduler;
  yield* scheduler.register("bot-morning-briefs", runDueBriefs());

  /** Whether quiet hours since `sinceMs` kept news from the user that they have not seen since. */
  const heldBackNews = Effect.fn("BotService.heldBackNews")(function* (bot: Bot, sinceMs: number) {
    const shell = yield* threads
      .getThreadShell(bot.threadId)
      .pipe(Effect.orElseSucceed(() => null));
    const seenMs = Math.max(
      sinceMs,
      shell?.lastVisitedAt == null ? 0 : DateTime.toEpochMillis(shell.lastVisitedAt),
    );
    const heldBack = (atMs: number) => atMs > seenMs && inBotQuietHours(bot.quietHours, atMs);
    const runs = yield* store.listRunsSince(
      bot.id,
      DateTime.formatIso(DateTime.makeUnsafe(sinceMs)),
    );
    const ownNews = runs.some((run) => {
      const kind = heldBack(Date.parse(run.at)) ? botRunNotification(run, bot.muted)?.kind : null;
      return kind != null && kind !== "needs_you";
    });
    return (
      ownNews ||
      // The answer to what the user last asked it.
      (!bot.muted &&
        shell?.latestRunCompletedAt != null &&
        (shell.status === "completed" || shell.status === "failed") &&
        !runs.some((run) => run.runId === shell.latestRunId) &&
        heldBack(DateTime.toEpochMillis(shell.latestRunCompletedAt)))
    );
  });

  const tellAfterQuietHours = Effect.fn("BotService.tellAfterQuietHours")(function* () {
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    if (yield* quietHoursDue.isIdle(nowMs)) return;
    const readVersion = yield* quietHoursDue.version;
    let nextAtMs = Number.POSITIVE_INFINITY;
    for (const { botId, quietHours, toldAtMs } of yield* store.listQuietHours()) {
      const end = { time: quietHours.to, timeZone: quietHours.timeZone };
      const endedAtMs = nextMorningBriefAt(end, toldAtMs);
      if (endedAtMs !== null && endedAtMs <= nowMs && !inBotQuietHours(quietHours, nowMs)) {
        yield* Effect.gen(function* () {
          yield* store.markQuietHoursTold(botId, DateTime.formatIso(DateTime.makeUnsafe(nowMs)));
          const bot = yield* store.get(botId);
          if (bot !== null && (yield* heldBackNews(bot, toldAtMs)))
            yield* store.setBotNotice(botId, { notice: { _tag: "waited" } });
        }).pipe(
          Effect.catch((cause) =>
            Effect.logWarning("Could not tell what quiet hours held back", { botId, cause }),
          ),
        );
      }
      nextAtMs = Math.min(nextAtMs, nextMorningBriefAt(end, nowMs) ?? Number.POSITIVE_INFINITY);
    }
    yield* quietHoursDue.record(readVersion, nextAtMs, nowMs);
  });
  yield* scheduler.register("bot-quiet-hours", tellAfterQuietHours());

  const localDay = DateTime.withCurrentZoneLocal(DateTime.nowInCurrentZone).pipe(
    Effect.map(DateTime.formatIsoDate),
  );
  let day = yield* localDay;
  yield* scheduler.register(
    "bot-day",
    Effect.gen(function* () {
      const today = yield* localDay;
      if (today === day) return;
      day = today;
      yield* PubSub.publish(outsideChanges, undefined);
    }),
  );

  return BotService.of({
    list,
    subscribe,
    findByThreadId: store.findByThreadId,
    find,
    create,
    update,
    setPaused,
    setScreenWatch,
    screenGlance,
    delete: remove,
    clearChat,
    listMemory,
    addMemory,
    updateMemory,
    deleteMemory,
    listArtifacts,
    listSkills,
    deleteSkill,
    useSkill,
    setReasoning,
    listActivity,
    sendBotMessage,
    remoteRequestDepth,
    resolveFiles,
    receiveRemoteMessage,
    remoteAnswer,
    updateCall,
    deliverRemoteAnswer,
    attachFiles,
    addAnswerFiles,
    watchThread,
    setWatch,
    stopWatching,
    remoteWatches,
    remoteSessionRead,
    remoteSessionGone,
    remoteSessionWake,
    remoteBotSent,
    logRemoteAnswer,
    remoteSessionStep,
    remoteContactLost,
    logSessionStop,
    noteSessionRead,
    session,
    saveThreadFiles,
    startMaker,
    stayQuiet,
    offerChoices,
    react,
    reactions: SubscriptionRef.changes(reactionsRef),
    subscribeLive: SubscriptionRef.changes(liveRef),
    subscribeHiddenRuns,
    reactToMessage,
    botReactToMessage,
    subscribeMessageReactions,
    askOk,
    answerOk,
    undoOk,
    retryRun,
    subscribeOkCards,
    deletePet,
    tag,
    wakeForTag,
    replyInThread,
    postThreadNote,
    describeTaggedThread,
    sendFromLinkedBot,
    subscribeThreadNotes,
    watchForLinkedBot,
    stopThreadWatcher,
    linkedWakes: PubSub.subscribe(linkedWakesPubSub),
    receiveLinkedWake,
    receiveRemoteTag,
    ...requests,
  });
});

export const layer = Layer.effect(BotService, make);
