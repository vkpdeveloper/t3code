import {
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
  type BotSetPausedInput,
  type BotUpdateInput,
  CommandId,
  MessageId,
  type OrchestrationV2Actor,
  type OrchestrationV2CreationSource,
  type ScheduledTask,
  type ScheduledTaskUpsertSchedule,
  type ThreadId,
  botPetStates,
  BUILT_IN_BOT_PET_IDS,
  formatBotMessage,
  isBuiltInBotPetId,
} from "@t3tools/contracts";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Stream from "effect/Stream";
import * as SubscriptionRef from "effect/SubscriptionRef";

import * as ThreadLaunchService from "../orchestration-v2/ThreadLaunchService.ts";
import * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import * as ManagedProjectFolders from "../project/ManagedProjectFolders.ts";
import * as ScheduledTaskService from "../scheduledTasks/ScheduledTaskService.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as BotStore from "./BotStore.ts";
import { botMakerPrompt } from "./botMakerPrompt.ts";
import * as BotPets from "./pets/BotPets.ts";
import { watchUnattendedRun } from "./unattendedRun.ts";

const ARTIFACT_LIST_LIMIT = 1_000;
const ARTIFACT_MAX_DEPTH = 8;
const BOT_MESSAGE_MAX_LENGTH = 8_000;
// Two bots answering each other would otherwise run forever. Per hour, a pair may exchange a few
// messages and a bot may take a bounded number from all bots.
export const BOT_MESSAGES_PER_PAIR_PER_HOUR = 4;
export const BOT_MESSAGES_PER_BOT_PER_HOUR = 12;
// Long enough to notice in the sidebar, short enough that the status shows again soon.
const BOT_REACTION_DURATION = "3 seconds";

export interface BotRoutineInput {
  readonly title: string;
  readonly prompt: string;
  readonly schedule: ScheduledTaskUpsertSchedule;
}

export interface BotOrigin {
  readonly createdBy: OrchestrationV2Actor;
  readonly creationSource: OrchestrationV2CreationSource;
}

/** Why a bot message must not be delivered, or null; counts cover the last hour. */
export function botMessageRefusal(input: {
  readonly fromBotId: BotId;
  readonly toBotId: BotId;
  readonly pairCount: number;
  readonly receivedCount: number;
}): string | null {
  if (input.fromBotId === input.toBotId) return "A bot cannot message itself.";
  if (input.pairCount >= BOT_MESSAGES_PER_PAIR_PER_HOUR)
    return `That bot already had ${BOT_MESSAGES_PER_PAIR_PER_HOUR} messages from you in the last hour. Wait, or tell the user instead.`;
  if (input.receivedCount >= BOT_MESSAGES_PER_BOT_PER_HOUR)
    return `That bot already had ${BOT_MESSAGES_PER_BOT_PER_HOUR} bot messages in the last hour. Try again later.`;
  return null;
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
    /** Delivers `text` into another bot's thread as a message from `from`, within the loop guard. */
    readonly sendBotMessage: (input: {
      readonly from: Bot;
      readonly to: string;
      readonly text: string;
    }) => Effect.Effect<{ readonly bot: Bot }, BotError>;
    /** Launches a No project thread whose agent interviews the user and makes the bot. */
    readonly startMaker: (input: {
      readonly modelSelection: Bot["modelSelection"];
    }) => Effect.Effect<{ readonly threadId: ThreadId }, BotError>;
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
  }
>()("t3/bots/BotService") {}

const make = Effect.gen(function* () {
  const store = yield* BotStore.BotStore;
  const threadLaunch = yield* ThreadLaunchService.ThreadLaunchService;
  const threads = yield* ThreadManagementService.ThreadManagementService;
  const managedFolders = yield* ManagedProjectFolders.ManagedProjectFolders;
  const scheduledTasks = yield* ScheduledTaskService.ScheduledTaskService;
  const pets = yield* BotPets.BotPets;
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

  const create: BotService["Service"]["create"] = Effect.fn("BotService.create")(function* (input) {
    yield* requireEnabled;
    yield* requirePet(input.pet);
    const botId = BotIdSchema.make(`bot-${yield* random.uuidV4().pipe(Effect.orDie)}`);
    const { projectId } = yield* managedFolders.ensureScratchProject.pipe(
      Effect.mapError((cause) => botError("Could not prepare the bot's project.", botId, cause)),
    );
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
    // A settled thread can leave the shell snapshot; a bot's thread stays in view.
    yield* threads
      .dispatch({
        type: "thread.auto-settle.set",
        commandId: CommandId.make(`bot-auto-settle:${botId}`),
        threadId: launched.threadId,
        enabled: false,
      })
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Could not keep the bot's thread from settling", { botId, cause }),
        ),
      );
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
    const bot = yield* store.update(input.botId, {
      ...(input.name === undefined ? {} : { name: input.name }),
      ...(input.pet === undefined ? {} : { pet: input.pet }),
      ...(input.instructions === undefined ? {} : { instructions: input.instructions }),
      ...(input.antiJobs === undefined ? {} : { antiJobs: input.antiJobs }),
      ...(input.routineModelSelection === undefined
        ? {}
        : { routineModelSelection: input.routineModelSelection }),
      ...(input.dailyRunCap === undefined ? {} : { dailyRunCap: input.dailyRunCap }),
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

  const sendBotMessage: BotService["Service"]["sendBotMessage"] = Effect.fn(
    "BotService.sendBotMessage",
  )(function* (input) {
    yield* requireEnabled;
    const target = yield* find(input.to);
    if (target === null) return yield* botError("No bot on this machine has that name or id.");
    const text = input.text.trim();
    if (text.length === 0 || text.length > BOT_MESSAGE_MAX_LENGTH)
      return yield* botError(
        `A bot message needs between 1 and ${BOT_MESSAGE_MAX_LENGTH} characters.`,
        target.id,
      );
    const since = DateTime.formatIso(DateTime.subtract(yield* DateTime.now, { hours: 1 }));
    const refusal = botMessageRefusal({
      fromBotId: input.from.id,
      toBotId: target.id,
      pairCount: yield* store.countBotMessages({
        toBotId: target.id,
        fromBotId: input.from.id,
        since,
      }),
      receivedCount: yield* store.countBotMessages({ toBotId: target.id, since }),
    });
    if (refusal !== null) return yield* botError(refusal, target.id);
    if (target.paused) {
      yield* store.startActivity({
        botId: target.id,
        trigger: "bot_message",
        runId: null,
        fromBotId: input.from.id,
        skipped: "The bot is paused.",
      });
      return yield* botError(`${target.name} is paused and did not get the message.`, target.id);
    }
    const id = yield* random.uuidV4().pipe(Effect.orDie);
    const sent = yield* threads
      .sendToThread({
        projectId: target.projectId,
        commandId: CommandId.make(`bot-message:${id}`),
        threadId: target.threadId,
        messageId: MessageId.make(`bot-message:${id}`),
        senderThreadId: input.from.threadId,
        text: formatBotMessage(input.from.name, text),
        attachments: [],
        mode: "queue",
        ...(target.routineModelSelection === null
          ? {}
          : { modelSelection: target.routineModelSelection }),
        createdBy: "agent",
        creationSource: "server",
      })
      .pipe(
        Effect.mapError((cause) => botError("Could not deliver the message.", target.id, cause)),
      );
    const activityId = yield* store.startActivity({
      botId: target.id,
      trigger: "bot_message",
      runId: sent.run.id,
      fromBotId: input.from.id,
    });
    yield* watchUnattendedRun({
      store,
      threads,
      bot: target,
      activityId,
      runId: sent.run.id,
      ...(target.routineModelSelection === null
        ? {}
        : {
            routineModel: {
              used: target.routineModelSelection,
              previous: (yield* withThreadModel(target)).modelSelection,
            },
          }),
    }).pipe(Effect.forkIn(serviceScope));
    return { bot: target };
  });

  const startMaker: BotService["Service"]["startMaker"] = Effect.fn("BotService.startMaker")(
    function* (input) {
      yield* requireEnabled;
      const { projectId } = yield* managedFolders.ensureScratchProject.pipe(
        Effect.mapError((cause) => botError("Could not prepare the No project.", undefined, cause)),
      );
      const id = yield* random.uuidV4().pipe(Effect.orDie);
      const customPets = yield* pets.list.pipe(
        Effect.map((listed) => listed.custom),
        Effect.orElseSucceed(() => []),
      );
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
          initialMessage: { text: botMakerPrompt(customPets), attachments: [] },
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
          "Only a run nobody asked for (a routine, a webhook or a bot message) can stay quiet. Reply to the user instead.",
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
  yield* store.listRunningActivity().pipe(
    Effect.flatMap((running) =>
      Effect.forEach(
        running,
        (entry) =>
          entry.runId === null
            ? Effect.void
            : store.get(entry.botId).pipe(
                Effect.flatMap((bot) =>
                  bot === null || entry.runId === null
                    ? Effect.void
                    : watchUnattendedRun({
                        store,
                        threads,
                        bot,
                        activityId: entry.id,
                        runId: entry.runId,
                      }).pipe(Effect.forkIn(serviceScope), Effect.asVoid),
                ),
              ),
        { discard: true },
      ),
    ),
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
    listMemory,
    addMemory,
    updateMemory,
    deleteMemory,
    listArtifacts,
    listActivity,
    sendBotMessage,
    startMaker,
    stayQuiet,
    react,
    reactions: SubscriptionRef.changes(reactionsRef),
    deletePet,
  });
});

export const layer = Layer.effect(BotService, make);
