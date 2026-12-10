import {
  BOT_MAKER_MESSAGE_ID_PREFIX,
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX,
  type Bot,
  type BotActivityListInput,
  type BotActivityListResult,
  type BotArtifactEntry,
  type BotArtifactsListResult,
  type BotCreateInput,
  type BotDeleteInput,
  type BotDeleteResult,
  BotError,
  type BotId,
  BotId as BotIdSchema,
  type BotListResult,
  type BotMemoryAddInput,
  type BotMemoryDeleteInput,
  type BotMemoryListResult,
  type BotMemoryNoteResult,
  type BotMemoryUpdateInput,
  type BotMutationResult,
  type BotPetDeleteInput,
  BotPetInUseError,
  type BotPetNotFoundError,
  BotPetStorageError,
  type BotReaction,
  type BotSession,
  type BotSetPausedInput,
  type BotStopWatchingInput,
  type BotUpdateInput,
  type BotWatchThreadInput,
  type ChatAttachment,
  type ChatFileAttachment,
  type ChatImageAttachment,
  CommandId,
  MessageId,
  type OrchestrationV2Actor,
  type OrchestrationV2ConversationMessage,
  type OrchestrationV2CreationSource,
  type OrchestrationV2Run,
  type OrchestrationV2ThreadShell,
  type ProjectId,
  type RunId,
  type ScheduledTask,
  type ScheduledTaskUpsertSchedule,
  type ThreadId,
  botPetStates,
  BUILT_IN_BOT_PET_IDS,
  formatBotMessage,
  isBuiltInBotPetId,
  isOrchestrationV2WorkActive,
} from "@t3tools/contracts";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Ref from "effect/Ref";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as SubscriptionRef from "effect/SubscriptionRef";

import {
  SUBAGENT_RESULT_TURN_ITEM_TYPES,
  subagentResultForRun,
} from "@t3tools/provider-core/server/subagentProjection";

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
import * as ThreadLaunchService from "../orchestration-v2/ThreadLaunchService.ts";
import * as ThreadMessageIntake from "../orchestration-v2/ThreadMessageIntake.ts";
import * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import * as ManagedProjectFolders from "../project/ManagedProjectFolders.ts";
import * as ScheduledTaskService from "../scheduledTasks/ScheduledTaskService.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as SecretRequests from "../secrets/SecretRequests.ts";
import { botFileAccess } from "./botFiles.ts";
import { makeBotRequests, pendingSecretWakeNote } from "./botRequests.ts";
import * as BotSecrets from "./BotSecrets.ts";
import * as BotStore from "./BotStore.ts";
import type { BotWatch } from "./BotStore.ts";
import { botMakerPrompt } from "./botMakerPrompt.ts";
import * as BotPets from "./pets/BotPets.ts";
import {
  type BotSessionWake,
  botSessionWake,
  botSessionWakeText,
  goalWakeStep,
  shouldWakeBot,
} from "./sessionWatch.ts";
import {
  answerStep,
  unattendedRunContext,
  unattendedRunRefusal,
  watchUnattendedRun,
} from "./unattendedRun.ts";

const ARTIFACT_LIST_LIMIT = 1_000;
const ARTIFACT_MAX_DEPTH = 8;
const BOT_MESSAGE_MAX_LENGTH = 8_000;
// As many as one agent send may carry.
const BOT_MESSAGE_MAX_FILES = 8;
// Long enough to notice in the sidebar, short enough that the status shows again soon.
const BOT_REACTION_DURATION = "3 seconds";
const SEEN_MESSAGES_KEPT = 5_000;
const isPullRequestWake = (message: OrchestrationV2ConversationMessage) =>
  message.role === "user" && message.id.startsWith(PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX);
// A bot's launch tool sends the opening prompt as it creates the thread.
const LAUNCH_MESSAGE_WINDOW_MS = 60_000;
// An answer is the receiving bot's whole reply; past this it is cut, with a note.
const BOT_ANSWER_MAX_LENGTH = 40_000;
// The longest an answer waits on work its request started; then it goes as it stands.
const BOT_ANSWER_HOLD_MAX = "2 hours";
// A clear the bot asked for waits this long for its turn; then the deletion stops that turn.
const CLEAR_CHAT_WAIT_MS = 2 * 60 * 60 * 1000;

/** Another bot's request, from its first run until its answer goes back. */
interface AnswerTracker {
  readonly receiver: Bot;
  readonly askerId: BotId;
  readonly firstRunId: RunId;
  readonly startedAtMs: number;
  /** The first run and the follow-ups its work woke; delegates of any of them hold the answer. */
  readonly runIds: Set<RunId>;
  readonly openFollowUps: Set<RunId>;
  /** Their activity entries, whose answer files go with the answer. */
  readonly activityIds: Array<string>;
  /** The newest reply, sent marked partial when a later run adds nothing. */
  lastReply: string;
  firstEnded: boolean;
  held: boolean;
  done: boolean;
}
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

export class BotService extends Context.Service<
  BotService,
  {
    readonly list: () => Effect.Effect<BotListResult, BotError>;
    readonly subscribe: () => Stream.Stream<BotListResult, BotError>;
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
    }) => Effect.Effect<Omit<BotSession, "goal" | "followUpsToday" | "startedByBot">, BotError>;
    /** The user's way to start, stop or change a watch, with its goal. */
    readonly setWatch: (input: BotWatchThreadInput) => Effect.Effect<BotMutationResult, BotError>;
    /** The user's way out of a watch: the bot is no longer woken for that session. */
    readonly stopWatching: (
      input: BotStopWatchingInput,
    ) => Effect.Effect<BotMutationResult, BotError>;
    /** Plays one of the bot's pet states on its avatar for a moment. */
    readonly react: (input: {
      readonly bot: Bot;
      readonly stateId: string;
    }) => Effect.Effect<void, BotError>;
    readonly reactions: Stream.Stream<ReadonlyArray<BotReaction>>;
    /** Deletes a pet, refusing a custom pet that a bot still uses. */
    readonly deletePet: (
      input: BotPetDeleteInput,
    ) => Effect.Effect<void, BotPetInUseError | BotPetNotFoundError | BotPetStorageError>;
    /** Marks the bot's running unattended run as quiet. */
    readonly stayQuiet: (input: {
      readonly bot: Bot;
      readonly reason: string;
    }) => Effect.Effect<void, BotError>;
    /** Answers an approval or question a session the bot watches waits on, and logs it. */
    readonly answerRequest: ReturnType<typeof makeBotRequests>["answerRequest"];
    /** Fills a watched session's secret card with the bot's stored secrets, by name. */
    readonly giveSecret: ReturnType<typeof makeBotRequests>["giveSecret"];
  }
>()("t3/bots/BotService") {}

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

  // The thread is the truth for the model a person picks mid-conversation.
  const withThreadModel = (bot: Bot) =>
    threads.getThreadShell(bot.threadId).pipe(
      Effect.map((shell) =>
        shell === null ? bot : { ...bot, modelSelection: shell.modelSelection },
      ),
      Effect.orElseSucceed(() => bot),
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

  const list: BotService["Service"]["list"] = Effect.fn("BotService.list")(function* () {
    const bots = yield* store.list();
    return { bots: yield* Effect.forEach(bots, withThreadModel) };
  });

  const subscribe: BotService["Service"]["subscribe"] = () =>
    Stream.concat(Stream.fromEffect(list()), store.changes.pipe(Stream.mapEffect(() => list())));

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
    });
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
    return { bot: yield* withThreadModel(bot) };
  });

  const setPaused: BotService["Service"]["setPaused"] = Effect.fn("BotService.setPaused")(
    function* (input) {
      yield* requireBot(input.botId);
      const bot = yield* store.update(input.botId, { paused: input.paused });
      return { bot: yield* withThreadModel(bot) };
    },
  );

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
    const bot = yield* withThreadModel(yield* requireBot(botId));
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
    return { bot: yield* withThreadModel(moved) };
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

  /** Puts a message from `from` in `to`'s thread and follows the run it starts. */
  const deliverToBot = Effect.fn("BotService.deliverToBot")(function* (input: {
    readonly kind: "request" | "answer";
    readonly from: Bot;
    readonly to: Bot;
    readonly text: string;
    readonly attachments: ReadonlyArray<ChatAttachment>;
  }) {
    const { from, to } = input;
    if (to.paused) {
      yield* store.startActivity({
        botId: to.id,
        trigger: "bot_message",
        runId: null,
        fromBotId: from.id,
        skipped: "The bot is paused.",
      });
      return yield* botError(`${to.name} is paused and did not get the message.`, to.id);
    }
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const sent = yield* ThreadMessageIntake.sendToThread({
      projectId: to.projectId,
      commandId: CommandId.make(`bot-message:${id}`),
      threadId: to.threadId,
      messageId: MessageId.make(`bot-message:${id}`),
      senderThreadId: from.threadId,
      text: formatBotMessage(input.kind, from.name, input.text),
      attachments: input.attachments,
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
    const activityId = yield* store.startActivity({
      botId: to.id,
      trigger: "bot_message",
      runId: sent.run.id,
      fromBotId: from.id,
      ...(input.kind === "request" ? { answerToBotId: from.id } : {}),
    });
    const tracker =
      input.kind === "request"
        ? yield* openAnswer(to, from.id, sent.run.id, activityId)
        : undefined;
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
              previous: (yield* withThreadModel(to)).modelSelection,
            },
          }),
      ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, false) }),
    }).pipe(Effect.forkIn(serviceScope));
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

  const openAnswer = Effect.fnUntraced(function* (
    receiver: Bot,
    askerId: BotId,
    runId: RunId,
    activityId: string,
  ) {
    const tracker: AnswerTracker = {
      receiver,
      askerId,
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
      const asker = yield* store.get(tracker.askerId);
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
      yield* deliverToBot({
        kind: "answer",
        from: tracker.receiver,
        to: asker,
        text: `${text}${staged.note}`,
        attachments: staged.attachments,
      });
    },
    (effect, tracker) =>
      effect.pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not send a bot's answer back", {
            botId: tracker.receiver.id,
            askerId: tracker.askerId,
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
    yield* deliverToBot({ kind: "request", from: input.from, to: target, text, attachments });
    return { bot: target };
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

  const stayQuiet: BotService["Service"]["stayQuiet"] = Effect.fn("BotService.stayQuiet")(
    function* (input) {
      const shell = yield* threads
        .getThreadShell(input.bot.threadId)
        .pipe(
          Effect.mapError((cause) =>
            botError("Could not read the bot's thread.", input.bot.id, cause),
          ),
        );
      const runId = shell?.activeRunId ?? null;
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
  });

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

  // Which threads are bots' own and which threads bots watch, kept in memory so the domain
  // event stream is filtered without a query per event.
  const index = yield* Ref.make({
    botThreads: new Map<ThreadId, BotId>(),
    watches: new Map<ThreadId, ReadonlyArray<BotWatch>>(),
  });
  // Serialized, so a reload that read the database earlier never lands after a later one.
  const reloadLock = yield* Semaphore.make(1);
  const reloadIndex = Effect.gen(function* () {
    const bots = yield* store.list();
    const watches = yield* store.listWatches();
    const byThread = new Map<ThreadId, Array<BotWatch>>();
    for (const watch of watches) {
      byThread.set(watch.threadId, [...(byThread.get(watch.threadId) ?? []), watch]);
    }
    yield* Ref.set(index, {
      botThreads: new Map(bots.map((bot) => [bot.threadId, bot.id])),
      watches: byThread,
    });
  }).pipe(
    reloadLock.withPermits(1),
    Effect.catch((cause) => Effect.logWarning("Could not index bot sessions", { cause })),
  );
  // One check at a time, so two events for one transition wake the bot once.
  const watchLock = yield* Semaphore.make(1);

  const wakeForSession = Effect.fn("BotService.wakeForSession")(function* (
    watch: BotWatch,
    shell: OrchestrationV2ThreadShell,
    wake: BotSessionWake,
  ) {
    yield* store.setLastWakeKey(watch.botId, watch.threadId, wake.key);
    const bot = yield* store.get(watch.botId);
    if (bot === null) return;
    const budget =
      watch.goal === null
        ? null
        : goalWakeStep(watch.followUps, DateTime.toEpochMillis(yield* DateTime.now));
    if (budget?.step === "skip") return;
    const refusal = yield* unattendedRunRefusal(store, serverSettings, bot);
    if (refusal !== null) {
      yield* store.startActivity({
        botId: bot.id,
        trigger: "session",
        runId: null,
        skipped: refusal,
      });
      return;
    }
    if (budget !== null) yield* store.setFollowUps(bot.id, watch.threadId, budget.followUps);
    const limitReached = budget?.step === "limit-reached";
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const sent = yield* threads
      .sendToThread({
        projectId: bot.projectId,
        commandId: CommandId.make(`bot-session:${id}`),
        threadId: bot.threadId,
        messageId: MessageId.make(`${BOT_SESSION_WAKE_MESSAGE_ID_PREFIX}${id}`),
        text:
          botSessionWakeText({
            wake,
            title: shell.title,
            threadId: shell.id,
            goal: watch.goal,
            limitReached,
          }) + (yield* pendingSecretWakeNote(threads, shell)),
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
    // A session started while the bot answers another bot is that request's work.
    const tracker = joinAnswer(
      bot.id,
      sent.run.id,
      (open) => DateTime.toEpochMillis(shell.createdAt) >= open.startedAtMs,
    );
    const activityId = yield* store.startActivity({
      botId: bot.id,
      trigger: "session",
      runId: sent.run.id,
      ...(tracker === undefined ? {} : { answerToBotId: tracker.askerId }),
    });
    tracker?.activityIds.push(activityId);
    yield* watchUnattendedRun({
      store,
      threads,
      bot,
      activityId,
      runId: sent.run.id,
      ...(watch.goal === null
        ? {}
        : {
            label: limitReached
              ? `Stopped following up on "${shell.title}": daily limit reached.`
              : `Checked "${shell.title}" against its goal.`,
          }),
      ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, true) }),
      ...(bot.routineModelSelection === null
        ? {}
        : {
            routineModel: {
              used: bot.routineModelSelection,
              previous: (yield* withThreadModel(bot)).modelSelection,
            },
          }),
    }).pipe(Effect.forkIn(serviceScope));
  });

  const checkWatchedThread = (threadId: ThreadId) =>
    watchLock.withPermits(1)(
      Effect.gen(function* () {
        const watches = (yield* Ref.get(index)).watches.get(threadId) ?? [];
        if (watches.length === 0) return;
        const shell = yield* threads.getThreadShell(threadId);
        if (shell === null) return;
        const wake = botSessionWake(shell);
        let woke = false;
        for (const watch of watches) {
          if (!shouldWakeBot(wake, watch.lastWakeKey)) continue;
          woke = true;
          yield* wakeForSession(watch, shell, wake).pipe(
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
    if (!launched) return;
    // Watched from the start: the bot is woken when it finishes without having to ask.
    yield* store.recordSession(botId, {
      threadId: shell.id,
      projectId: shell.projectId,
      title: shell.title,
      watching: true,
    });
    yield* reloadIndex;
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

  const saveThreadFiles: BotService["Service"]["saveThreadFiles"] = Effect.fn(
    "BotService.saveThreadFiles",
  )(function* (input) {
    if (!(input.bot.sessions ?? []).some((session) => session.threadId === input.threadId))
      return yield* botError(
        "Only a session you started or watch here can be read. Use `bot_watch_thread` first.",
        input.bot.id,
      );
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

  const watchThread: BotService["Service"]["watchThread"] = Effect.fn("BotService.watchThread")(
    function* (input) {
      if (input.threadId === input.bot.threadId)
        return yield* botError("A bot cannot watch its own thread.", input.bot.id);
      const shell = yield* describeSession(input.threadId);
      if (shell === null) return yield* botError("No thread on this machine has that id.");
      const session = {
        threadId: shell.id,
        projectId: shell.projectId,
        title: shell.title,
        watching: input.watching,
      };
      const goal = input.goal === undefined ? undefined : input.goal?.trim() || null;
      // A thread that already finished is not news, unless a new goal makes its state worth checking.
      const checkNow = input.watching && typeof goal === "string";
      yield* store.setWatching(input.bot.id, session, botSessionWake(shell)?.key ?? null, goal);
      if (checkNow) yield* store.setLastWakeKey(input.bot.id, shell.id, null);
      yield* reloadIndex;
      if (checkNow) yield* checkWatchedThread(shell.id);
      return { ...session, startedAt: DateTime.formatIso(shell.createdAt) };
    },
  );

  const setWatch: BotService["Service"]["setWatch"] = Effect.fn("BotService.setWatch")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      yield* watchThread({ bot, ...input });
      return { bot: yield* withThreadModel(yield* requireBot(bot.id)) };
    },
  );

  const stopWatching: BotService["Service"]["stopWatching"] = Effect.fn("BotService.stopWatching")(
    function* (input) {
      const bot = yield* requireBot(input.botId);
      const session = bot.sessions?.find((candidate) => candidate.threadId === input.threadId);
      if (session === undefined) return yield* botError("That session is not listed.", bot.id);
      yield* store.setWatching(bot.id, { ...session, watching: false }, null);
      yield* reloadIndex;
      const updated = yield* requireBot(bot.id);
      return { bot: yield* withThreadModel(updated) };
    },
  );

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
      ...(tracker === undefined ? {} : { answerToBotId: tracker.askerId }),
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
      if (event.type === "message.updated") {
        const sender = event.payload.senderThreadId;
        const botId = sender === undefined ? undefined : current.botThreads.get(sender);
        if (
          botId === undefined ||
          event.payload.role !== "user" ||
          current.botThreads.has(event.threadId)
        ) {
          return;
        }
        if (seenBotSends.has(event.payload.id)) return;
        seenBotSends.add(event.payload.id);
        yield* noteBotSend(botId, event.payload);
        return;
      }
      if (
        (event.type === "run.updated" ||
          event.type === "runtime-request.updated" ||
          // A secret card is a turn item, not a runtime request.
          (event.type === "turn-item.updated" && event.payload.type === "secret_request")) &&
        current.watches.has(event.threadId)
      ) {
        yield* checkWatchedThread(event.threadId);
      }
    }).pipe(
      Effect.catch((cause) => Effect.logWarning("Could not follow a bot session", { cause })),
    ),
  ).pipe(Effect.ignoreCause({ log: true }), Effect.forkIn(serviceScope));
  // Transitions while the server was down wake the bot now; the stored key keeps them single.
  yield* Effect.forEach([...(yield* Ref.get(index)).watches.keys()], checkWatchedThread, {
    discard: true,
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
          : yield* openAnswer(bot, entry.answerToBotId, runId, entry.id);
      yield* watchUnattendedRun({
        store,
        threads,
        bot,
        activityId: entry.id,
        runId,
        ...(tracker === undefined ? {} : { answer: settleAnswer(tracker, false) }),
      }).pipe(Effect.forkIn(serviceScope));
    }
  }).pipe(
    Effect.catch((cause) => Effect.logWarning("Could not resume watching bot runs", { cause })),
  );

  return BotService.of({
    list,
    subscribe,
    findByThreadId: store.findByThreadId,
    find,
    create,
    update,
    setPaused,
    delete: remove,
    clearChat,
    listMemory,
    addMemory,
    updateMemory,
    deleteMemory,
    listArtifacts,
    listActivity,
    sendBotMessage,
    attachFiles,
    addAnswerFiles,
    watchThread,
    setWatch,
    stopWatching,
    logSessionStop,
    saveThreadFiles,
    startMaker,
    stayQuiet,
    react,
    reactions: SubscriptionRef.changes(reactionsRef),
    deletePet,
    ...requests,
  });
});

export const layer = Layer.effect(BotService, make);
