import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotError } from "@t3tools/contracts/bot";
import {
  BOT_PET_IMAGE_TIMEOUT_MINUTES,
  BOT_PET_MAX_LEARNED_STATES,
  botPetJobsForPet,
  type BotPetDrawFailure,
  type BotPetJob,
  type BotPetJobFailure,
} from "@t3tools/contracts/botPets";
import type { OrchestrationV2ThreadShell } from "@t3tools/contracts/orchestrationV2";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as Stream from "effect/Stream";

import { issueAttachmentDownloadUrl } from "../../../assets/AssetAccess.ts";
import * as PendingUploadOwners from "../../../assets/PendingUploadOwners.ts";
import * as BotService from "../../../bots/BotService.ts";
import { botSessionWake } from "../../../bots/sessionWatch.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as BotPets from "../../../bots/pets/BotPets.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import * as PeerForwarding from "../../../peer/PeerForwarding.ts";
import { LINK_CLIENT_NAME_PREFIX } from "../../../peer/PeerLinks.ts";
import * as RemoteBots from "../../../peer/RemoteBots.ts";
import { readCaller, unavailable } from "../../threadAccess.ts";
import { BOT_PEER_ANSWER_MAX_WAIT_MS } from "./peerTools.ts";
import { BotToolkit } from "./tools.ts";

// Bot errors carry messages written for the agent, such as a full memory or a bot message the limits refuse.
const botFailure = (error: BotError) =>
  new OrchestratorMcpFailure({ code: "invalid_request", message: error.message });

const botsOn = McpInvocationContext.McpInvocationContext.pipe(
  Effect.flatMap((scope) =>
    scope.bots === true
      ? Effect.void
      : Effect.fail(
          new OrchestratorMcpFailure({
            code: "capability_denied",
            message: "Bots is off on this machine. The user can turn it on in its Settings → Labs.",
          }),
        ),
  ),
);

const PET_JOB_FAILURES: Readonly<Record<BotPetJobFailure, string>> = {
  "image-generation-unavailable":
    "No Codex on this machine can draw: it needs image generation on.",
  "image-generation-failed": "Codex could not draw it.",
  "invalid-art": "The drawing came out uneven twice.",
  "learned-state-limit": `The pet already knows ${BOT_PET_MAX_LEARNED_STATES} motions; one must be removed first.`,
  "pet-not-found": "The pet is gone.",
  storage: "The pet files could not be saved.",
  interrupted: "The server stopped before it finished.",
};

const PET_DRAW_FAILURES: Readonly<Record<BotPetDrawFailure, string>> = {
  timeout: `Codex took over ${BOT_PET_IMAGE_TIMEOUT_MINUTES} minutes on one image.`,
  "no-image": "Codex finished without drawing an image.",
  "usage-limit": "Codex hit its usage or rate limit.",
  "signed-out": "Codex is signed out.",
  "image-generation-off": "Image generation is off in Codex.",
  "model-unsupported": "Codex's model cannot draw images.",
  network: "Codex could not reach its servers.",
  "codex-unavailable": "Codex could not start.",
  "codex-error": "Codex reported an error.",
};

const petJobForAgent = (job: BotPetJob) => ({
  jobId: job.id,
  kind: job.kind,
  label: job.label,
  status: job.status,
  imagesDrawn: `${job.progress.done} of ${job.progress.total}`,
  ...(job.drawnWith === undefined
    ? {}
    : {
        drawnWith: [
          job.drawnWith.provider,
          job.drawnWith.model ?? "Codex default model",
          job.drawnWith.reasoningEffort === undefined
            ? undefined
            : `${job.drawnWith.reasoningEffort} effort`,
        ]
          .filter((part) => part !== undefined)
          .join(" · "),
      }),
  ...(job.failure === undefined
    ? {}
    : {
        failure:
          job.drawFailure === undefined
            ? PET_JOB_FAILURES[job.failure]
            : PET_DRAW_FAILURES[job.drawFailure],
      }),
  ...(job.failureDetail === undefined ? {} : { failureDetail: job.failureDetail }),
});

/** Bots here, for a linked environment's bots: only a link calls the `bot_peer_*` tools. */
const linkedBots = Effect.gen(function* () {
  yield* botsOn;
  const scope = yield* McpInvocationContext.McpInvocationContext;
  if (scope.client?.linked !== true)
    return yield* new OrchestratorMcpFailure({
      code: "capability_denied",
      message: "Only a linked environment can call this tool.",
    });
  return yield* BotService.BotService;
});

/** Only a link calls the `bot_peer_*` tools; a note needs no Bots here, as the bot is not here. */
const linkedCaller = Effect.gen(function* () {
  const scope = yield* McpInvocationContext.McpInvocationContext;
  if (scope.client?.linked !== true)
    return yield* new OrchestratorMcpFailure({
      code: "capability_denied",
      message: "Only a linked environment can call this tool.",
    });
  return scope;
});

/** The linking machine's name, as its link session here is labeled. */
const linkedMachineName = (scope: McpInvocationContext.McpInvocationScope) => {
  const label = scope.client?.label ?? "";
  return label.startsWith(LINK_CLIENT_NAME_PREFIX)
    ? label.slice(LINK_CLIENT_NAME_PREFIX.length)
    : label;
};

/** The bot whose thread is calling; every bot-only tool acts as that bot. */
const callingBot = Effect.gen(function* () {
  yield* botsOn;
  const scope = yield* McpInvocationContext.McpInvocationContext;
  const bots = yield* BotService.BotService;
  const bot =
    scope.thread === undefined
      ? null
      : yield* bots.findByThreadId(scope.thread.threadId).pipe(Effect.mapError(botFailure));
  if (bot === null)
    return yield* new OrchestratorMcpFailure({
      code: "invalid_request",
      message: "Only a bot's own thread can use this tool.",
    });
  return { bot, bots };
});

// Enough of a bot's instructions for another bot to pick the right one.
const JOB_SUMMARY_MAX_LENGTH = 300;
const jobSummary = (text: string) => {
  const summary = text.trim().replaceAll(/\s+/g, " ");
  return summary.length > JOB_SUMMARY_MAX_LENGTH
    ? `${summary.slice(0, JOB_SUMMARY_MAX_LENGTH - 1)}…`
    : summary;
};

const sessionStatus = (shell: OrchestrationV2ThreadShell) => {
  const wake = botSessionWake(shell);
  if (wake !== null) return wake.kind;
  return shell.activeRunId === null ? ("idle" as const) : ("working" as const);
};

const isRemoteSession = (bots: BotService.BotService["Service"], bot: Bot, threadId: ThreadId) =>
  bots.session(bot.id, threadId).pipe(
    Effect.map((session) => session?.environmentId !== undefined),
    Effect.mapError(botFailure),
  );

/** A session on a linked machine, read there for the status a session here gets. */
const remoteSessionStatus = Effect.fn("BotToolkit.remoteSessionStatus")(function* (
  scope: McpInvocationContext.McpInvocationScope,
  environmentId: EnvironmentId,
  threadId: OrchestrationV2ThreadShell["id"],
) {
  const forwarding = yield* Effect.serviceOption(PeerForwarding.PeerForwarding);
  if (Option.isNone(forwarding)) return "lost-contact" as const;
  const read = yield* forwarding.value
    .readThread(scope, environmentId, { threadId, limit: 1, runLimit: 1 })
    .pipe(Effect.result);
  if (read._tag === "Failure")
    return read.failure.code === "thread_not_found" ? ("gone" as const) : ("lost-contact" as const);
  const { thread, recentRuns } = read.success;
  if (thread.pendingRequestCount > 0) return "needs-input" as const;
  if (thread.activeRunId !== null) return "working" as const;
  switch (recentRuns[0]?.status) {
    case "completed":
      return "finished" as const;
    case "failed":
    case "interrupted":
    case "cancelled":
      return "failed" as const;
    default:
      return "idle" as const;
  }
});

export const layer = McpToolAccess.toLayer(BotToolkit, {
  // A bot runs in full access with nobody watching, so only a caller at the broadest mode makes one.
  create_bot: McpToolAccess.writesOwnerWork("make bots", (input) =>
    Effect.gen(function* () {
      yield* botsOn;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const { caller } = yield* readCaller();
      const modelSelection = input.model ?? caller?.modelSelection;
      if (modelSelection === undefined)
        return yield* new OrchestratorMcpFailure({
          code: "invalid_request",
          message: "Outside a thread, a new bot needs `model`.",
        });
      const bots = yield* BotService.BotService;
      const { bot, routines } = yield* bots
        .create({
          name: input.name,
          pet: input.pet,
          instructions: input.instructions,
          antiJobs: input.antiJobs ?? "",
          modelSelection,
          ...(input.routineModel === undefined
            ? {}
            : { routineModelSelection: input.routineModel }),
          ...(input.dailyRunCap === undefined ? {} : { dailyRunCap: input.dailyRunCap }),
          ...(input.voice === undefined ? {} : { voice: input.voice }),
          ...(input.routines === undefined ? {} : { routines: input.routines }),
          origin: { createdBy: "agent", creationSource: "mcp" },
        })
        .pipe(Effect.mapError(botFailure));
      return {
        botId: bot.id,
        name: bot.name,
        threadId: bot.threadId,
        link: McpInvocationContext.threadLinkFor(scope, bot.threadId, bot.name),
        routines: routines.map((task) => ({
          scheduledTaskId: task.id,
          title: task.title,
          nextRunAt: task.nextRunAt,
          ...(task.webhook?.url == null ? {} : { webhookUrl: task.webhook.url }),
        })),
      };
    }),
  ),
  bot_remember: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const { noteId, text } = input;
      return yield* (
        noteId === undefined
          ? bots.addMemory({ botId: bot.id, text })
          : bots.updateMemory({ botId: bot.id, noteId, text })
      ).pipe(Effect.mapError(botFailure));
    }),
  ),
  bot_forget: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const { notes } = yield* bots
        .deleteMemory({ botId: bot.id, noteId: input.noteId })
        .pipe(Effect.mapError(botFailure));
      return { remaining: notes.length };
    }),
  ),
  bot_clear_chat: McpToolAccess.actsAsCaller(() =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots
        .clearChat({
          botId: bot.id,
          origin: { createdBy: "agent", creationSource: "mcp" },
          afterCurrentTurn: true,
        })
        .pipe(Effect.mapError(botFailure));
      return { clearsAfterThisTurn: true as const };
    }),
  ),
  bot_memory_read: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      return yield* bots.listMemory({ botId: bot.id }).pipe(Effect.mapError(botFailure));
    }),
  ),
  bot_skill_use: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      return yield* bots
        .useSkill({ botId: bot.id, name: input.name })
        .pipe(Effect.mapError(botFailure));
    }),
  ),
  bot_set_reasoning: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const set = yield* bots
        .setReasoning({ botId: bot.id, level: input.level })
        .pipe(Effect.mapError(botFailure));
      return {
        level: set.level,
        limit: set.limit,
        // Said plainly: models read on after a flag and answer twice.
        next: set.continuing
          ? `Stop here: end this turn now and write nothing more. A new turn at ${set.level} picks up the request.`
          : "Carry on in this turn.",
      };
    }),
  ),
  bot_stay_quiet: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.stayQuiet({ bot, reason: input.reason }).pipe(Effect.mapError(botFailure));
      return { quiet: true as const };
    }),
  ),
  bot_offer_choices: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.offerChoices({ bot, choices: input.choices }).pipe(Effect.mapError(botFailure));
      return { offered: input.choices };
    }),
  ),
  bot_message: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      // A name no bot here has is looked for on linked machines.
      if (
        input.machine !== undefined ||
        (yield* bots.find(input.to).pipe(Effect.mapError(botFailure))) === null
      ) {
        const scope = yield* McpInvocationContext.McpInvocationContext;
        const depth = yield* bots
          .remoteRequestDepth({ from: bot, to: input.to, machine: input.machine })
          .pipe(Effect.mapError(botFailure));
        return yield* (yield* RemoteBots.RemoteBots).message(scope, {
          from: bot,
          to: input.to,
          machine: input.machine,
          text: input.text,
          files: input.files ?? [],
          depth,
        });
      }
      const sent = yield* bots
        .sendBotMessage({
          from: bot,
          to: input.to,
          text: input.text,
          ...(input.files === undefined ? {} : { files: input.files }),
        })
        .pipe(Effect.mapError(botFailure));
      return { deliveredTo: sent.bot.name };
    }),
  ),
  bot_watch_thread: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      if (input.all !== undefined) {
        if (input.threadId !== undefined)
          return yield* new OrchestratorMcpFailure({
            code: "invalid_request",
            message: "Pass `threadId` or `all`, not both.",
          });
        yield* bots
          .update({ botId: bot.id, watchAll: input.all ? "machine" : "off" })
          .pipe(Effect.mapError(botFailure));
        return { watching: input.all, watchingAll: input.all };
      }
      if (input.threadId === undefined)
        return yield* new OrchestratorMcpFailure({
          code: "invalid_request",
          message: "Pass the `threadId` to watch, or `all`.",
        });
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const watching = input.watch ?? true;
      const there = input.environmentId === scope.environmentId ? undefined : input.environmentId;
      // Stopping needs no link: the watch is the bot's record here.
      if (there !== undefined && watching) {
        const session = yield* (yield* RemoteBots.RemoteBots).watch(scope, {
          bot,
          environmentId: there,
          threadId: input.threadId,
          ...(input.goal === undefined ? {} : { goal: input.goal }),
        });
        return { ...session, watching };
      }
      const session = yield* bots
        .watchThread({
          bot,
          threadId: input.threadId,
          watching,
          ...(input.goal === undefined ? {} : { goal: input.goal }),
          ...(input.userAsked === undefined ? {} : { userAsked: input.userAsked }),
        })
        .pipe(Effect.mapError(botFailure));
      return {
        threadId: session.threadId,
        title: session.title,
        watching: session.watching,
        ...(session.machine === undefined ? {} : { machine: session.machine }),
      };
    }),
  ),
  bot_reply_in_thread: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.replyInThread({ bot, ...input }).pipe(Effect.mapError(botFailure));
      return { posted: true as const };
    }),
  ),
  bot_sessions: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const threads = yield* ThreadManagementService.ThreadManagementService;
      const sessions = yield* Effect.forEach(
        bot.sessions ?? [],
        (session) =>
          Effect.gen(function* () {
            const listed = {
              threadId: session.threadId,
              watching: session.watching,
              startedAt: session.startedAt,
            };
            if (session.environmentId !== undefined) {
              return {
                ...listed,
                title: `${session.title} (on ${session.machine ?? "a linked machine"})`,
                link: McpInvocationContext.threadLinkFor(
                  { ...scope, environmentId: session.environmentId },
                  session.threadId,
                  session.title,
                ),
                status: yield* remoteSessionStatus(scope, session.environmentId, session.threadId),
                environmentId: session.environmentId,
              };
            }
            const shell = yield* threads
              .getThreadShell(session.threadId)
              .pipe(Effect.orElseSucceed(() => null));
            return {
              ...listed,
              title: shell?.title ?? session.title,
              link: McpInvocationContext.threadLinkFor(scope, session.threadId, session.title),
              status: shell === null ? ("gone" as const) : sessionStatus(shell),
            };
          }),
        // Sessions on linked machines are read there, so one slow machine does not hold the rest.
        { concurrency: 8 },
      );
      return { sessions };
    }),
  ),
  bot_answer_files: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.addAnswerFiles({ bot, files: input.files }).pipe(Effect.mapError(botFailure));
      return { added: input.files.length };
    }),
  ),
  bot_attach_files: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const attachments = yield* bots
        .attachFiles({ bot, files: input.files })
        .pipe(Effect.mapError(botFailure));
      return { attachments };
    }),
  ),
  bot_save_thread_files: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const saved = yield* bots
        .saveThreadFiles({
          bot,
          threadId: input.threadId,
          ...(input.names === undefined ? {} : { names: input.names }),
        })
        .pipe(Effect.mapError(botFailure));
      return { saved };
    }),
  ),
  // A session on a linked machine is answered there, over the link.
  bot_answer_request: McpToolAccess.writesThreads(
    (input) => [input.threadId],
    (input) =>
      Effect.gen(function* () {
        const { bot, bots } = yield* callingBot;
        if (yield* isRemoteSession(bots, bot, input.threadId))
          return yield* (yield* RemoteBots.RemoteBots).answerRequest(bot, input);
        return yield* bots.answerRequest({ bot, ...input }).pipe(Effect.mapError(botFailure));
      }),
  ),
  bot_give_secret: McpToolAccess.writesThreads(
    (input) => [input.threadId],
    (input) =>
      Effect.gen(function* () {
        const { bot, bots } = yield* callingBot;
        if (yield* isRemoteSession(bots, bot, input.threadId))
          return yield* (yield* RemoteBots.RemoteBots).giveSecret(bot, input);
        return yield* bots.giveSecret({ bot, ...input }).pipe(Effect.mapError(botFailure));
      }),
  ),
  bot_react: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const played = yield* bots
        .react({ bot, stateId: input.state })
        .pipe(Effect.mapError(botFailure));
      return played
        ? { playing: input.state }
        : {
            skipped:
              "Your pet just played two motions, so this one did not play. Do not retry; carry on.",
          };
    }),
  ),
  bot_watch_screen: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const updated = yield* bots
        .setScreenWatch({ botId: bot.id, on: input.on })
        .pipe(Effect.mapError(botFailure));
      return { watching: updated.screenWatch !== undefined };
    }),
  ),
  bot_react_message: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots
        .botReactToMessage({
          bot,
          emoji: input.emoji,
          ...(input.messageId === undefined ? {} : { messageId: input.messageId }),
        })
        .pipe(Effect.mapError(botFailure));
      return { reacted: input.emoji };
    }),
  ),
  bot_ask_ok: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const { routine, ...card } = input;
      yield* bots
        .askOk({
          bot,
          ...card,
          ...(routine === undefined
            ? {}
            : {
                routine: {
                  prompt: routine.prompt,
                  timeOfDay: routine.at,
                  ...(routine.weekdays === undefined ? {} : { weekdays: routine.weekdays }),
                },
              }),
        })
        .pipe(Effect.mapError(botFailure));
      return { asked: true as const };
    }),
  ),
  bot_pet_learn_motion: McpToolAccess.writes((input) =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const pets = yield* BotPets.BotPets;
      const job = yield* pets
        .learnMotion({
          petId: input.petId ?? bot.pet,
          motion: input.motion.trim(),
          ...(input.moods === undefined ? {} : { moods: input.moods }),
        })
        .pipe(
          Effect.mapError(
            (error) =>
              new OrchestratorMcpFailure({
                code:
                  error._tag === "ImageGenerationUnavailableError"
                    ? "provider_unavailable"
                    : error._tag === "BotPetStorageError"
                      ? "orchestration_error"
                      : "invalid_request",
                message: error.message,
              }),
          ),
        );
      return { jobId: job.id, status: job.status };
    }),
  ),
  bot_pet_cancel_motion: McpToolAccess.writes((input) =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const pets = yield* BotPets.BotPets;
      const cancelled = yield* pets
        .cancelJobs(input.jobId === undefined ? { petId: bot.pet } : { jobId: input.jobId })
        .pipe(
          Effect.mapError(
            (error) =>
              new OrchestratorMcpFailure({ code: "invalid_request", message: error.message }),
          ),
        );
      return { cancelled: cancelled.map((job) => ({ jobId: job.id, motion: job.label })) };
    }),
  ),
  bot_pet_jobs: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const pets = yield* BotPets.BotPets;
      const jobs = Option.getOrElse(yield* Stream.runHead(pets.jobs), () => []);
      return { jobs: botPetJobsForPet(jobs, bot.pet, 0).map(petJobForAgent) };
    }),
  ),
  bot_list: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const listed = yield* bots.list().pipe(Effect.mapError(botFailure));
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const machines = yield* (yield* RemoteBots.RemoteBots).list(scope);
      const unreachableMachines = machines.flatMap((listing) =>
        "unreachable" in listing ? [{ machine: listing.machine, reason: listing.unreachable }] : [],
      );
      return {
        bots: [
          ...listed.bots
            .filter((other) => other.id !== bot.id)
            .map((other) => ({
              id: other.id,
              name: other.name,
              pet: other.pet,
              job: jobSummary(other.instructions),
              paused: other.paused,
            })),
          ...machines.flatMap((listing) =>
            "bots" in listing
              ? listing.bots.map((other) => ({ ...other, machine: listing.machine }))
              : [],
          ),
        ],
        ...(unreachableMachines.length === 0 ? {} : { unreachableMachines }),
      };
    }),
  ),
  bot_peer_list: McpToolAccess.reads(() =>
    Effect.gen(function* () {
      const bots = yield* linkedBots;
      const listed = yield* bots.list().pipe(Effect.mapError(botFailure));
      return {
        bots: listed.bots.map((bot) => ({
          id: bot.id,
          name: bot.name,
          pet: bot.pet,
          job: jobSummary(bot.instructions),
          paused: bot.paused,
        })),
      };
    }),
  ),
  // Bots run in full access with nobody watching, so only a full-access link may wake one.
  bot_peer_message: McpToolAccess.writesOwnerWork("message bots here", (input) =>
    Effect.gen(function* () {
      const bots = yield* linkedBots;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const owner = McpInvocationContext.pendingUploadOwner(scope);
      const files = input.files ?? [];
      const uploads = yield* PendingUploadOwners.PendingUploadOwners;
      if (files.some((file) => !uploads.owns(file.id, owner)))
        return yield* new OrchestratorMcpFailure({
          code: "invalid_request",
          message: "Files must be pending uploads this link prepared.",
        });
      const sent = yield* bots
        .receiveRemoteMessage({
          from: { name: input.from, machine: linkedMachineName(scope) },
          owner,
          to: input.to,
          text: input.text,
          attachments: files,
          depth: input.depth,
        })
        .pipe(Effect.mapError(botFailure));
      return { requestId: sent.requestId, deliveredTo: sent.bot.name };
    }),
  ),
  bot_peer_answer: McpToolAccess.reads((input) =>
    Effect.gen(function* () {
      const bots = yield* linkedBots;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const answer = yield* bots
        .remoteAnswer({
          requestId: input.requestId,
          owner: McpInvocationContext.pendingUploadOwner(scope),
          timeoutMs: input.timeoutMs ?? BOT_PEER_ANSWER_MAX_WAIT_MS,
        })
        .pipe(Effect.mapError(botFailure));
      if (answer === null) return { status: "working" as const };
      const files = yield* Effect.forEach(answer.attachments, (attachment) =>
        issueAttachmentDownloadUrl({ attachmentId: attachment.id, fileName: attachment.name }).pipe(
          Effect.map((url) => ({ name: attachment.name, url })),
        ),
      ).pipe(Effect.mapError(unavailable));
      return {
        status: "answered" as const,
        text: answer.text,
        files,
        ...(answer.tag === undefined ? {} : { tag: answer.tag }),
      };
    }),
  ),
  // Like a message, a tag wakes a bot here, which runs in full access.
  bot_peer_tag: McpToolAccess.writesOwnerWork("tag bots here", (input) =>
    Effect.gen(function* () {
      const bots = yield* linkedBots;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const sent = yield* bots
        .receiveRemoteTag({
          owner: McpInvocationContext.pendingUploadOwner(scope),
          to: input.to,
          thread: {
            threadId: input.threadId,
            title: input.title,
            machine: linkedMachineName(scope),
            excerpt: input.excerpt,
          },
          text: input.text,
        })
        .pipe(Effect.mapError(botFailure));
      return {
        requestId: sent.requestId,
        deliveredTo: sent.bot.name,
        pet: sent.bot.pet,
        botThreadId: sent.bot.threadId,
      };
    }),
  ),
  bot_peer_wake: McpToolAccess.writesOwnerWork("wake bots here", (input) =>
    Effect.gen(function* () {
      const bots = yield* linkedBots;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      yield* bots
        .receiveLinkedWake({
          id: input.id,
          to: input.to,
          machine: linkedMachineName(scope),
          text: input.text,
        })
        .pipe(Effect.mapError(botFailure));
      return { woke: true as const };
    }),
  ),
  // Bots run in full access, so only a full-access link answers for one; its machine checks
  // that the bot watches the session and logs the answer.
  bot_peer_answer_request: McpToolAccess.writesOwnerWork("answer sessions here for bots", (input) =>
    Effect.gen(function* () {
      yield* linkedCaller;
      const bots = yield* BotService.BotService;
      const logged = yield* bots.answerInSession(input).pipe(Effect.mapError(botFailure));
      return { logged };
    }),
  ),
  bot_peer_give_secret: McpToolAccess.writesOwnerWork("answer sessions here for bots", (input) =>
    Effect.gen(function* () {
      yield* linkedCaller;
      const bots = yield* BotService.BotService;
      const title = yield* bots.fillSecretCard(input).pipe(Effect.mapError(botFailure));
      return { title };
    }),
  ),
  bot_peer_note: McpToolAccess.writesThreads(
    (input) => [input.threadId],
    (input) =>
      Effect.gen(function* () {
        const scope = yield* linkedCaller;
        const bots = yield* BotService.BotService;
        return yield* bots
          .postThreadNote({
            threadId: input.threadId,
            bot: { name: input.name, pet: input.pet, machine: linkedMachineName(scope) },
            author: input.author,
            text: input.text ?? null,
            outcome: input.outcome,
          })
          .pipe(Effect.mapError(botFailure));
      }),
  ),
});
