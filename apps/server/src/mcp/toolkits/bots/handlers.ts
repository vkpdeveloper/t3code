import {
  type BotError,
  type OrchestrationV2ThreadShell,
  OrchestratorMcpFailure,
} from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as BotService from "../../../bots/BotService.ts";
import { botSessionWake } from "../../../bots/sessionWatch.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as BotPets from "../../../bots/pets/BotPets.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import { readCaller } from "../../threadAccess.ts";
import { BotToolkit } from "./tools.ts";

// Bot errors carry messages written for the agent, such as a full memory or a loop refusal.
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
      return yield* bots
        .addMemory({ botId: bot.id, text: input.text })
        .pipe(Effect.mapError(botFailure));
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
  bot_stay_quiet: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.stayQuiet({ bot, reason: input.reason }).pipe(Effect.mapError(botFailure));
      return { quiet: true as const };
    }),
  ),
  bot_message: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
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
      const session = yield* bots
        .watchThread({
          bot,
          threadId: input.threadId,
          watching: input.watch ?? true,
          ...(input.goal === undefined ? {} : { goal: input.goal }),
        })
        .pipe(Effect.mapError(botFailure));
      return { threadId: session.threadId, title: session.title, watching: session.watching };
    }),
  ),
  bot_sessions: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const scope = yield* McpInvocationContext.McpInvocationContext;
      const threads = yield* ThreadManagementService.ThreadManagementService;
      const sessions = yield* Effect.forEach(bot.sessions ?? [], (session) =>
        threads.getThreadShell(session.threadId).pipe(
          Effect.orElseSucceed(() => null),
          Effect.map((shell) => ({
            threadId: session.threadId,
            title: shell?.title ?? session.title,
            link: McpInvocationContext.threadLinkFor(scope, session.threadId, session.title),
            status: shell === null ? ("gone" as const) : sessionStatus(shell),
            watching: session.watching,
            startedAt: session.startedAt,
          })),
        ),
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
  bot_answer_request: McpToolAccess.writesThreads(
    (input) => [input.threadId],
    (input) =>
      Effect.gen(function* () {
        const { bot, bots } = yield* callingBot;
        return yield* bots.answerRequest({ bot, ...input }).pipe(Effect.mapError(botFailure));
      }),
  ),
  bot_give_secret: McpToolAccess.writesThreads(
    (input) => [input.threadId],
    (input) =>
      Effect.gen(function* () {
        const { bot, bots } = yield* callingBot;
        return yield* bots.giveSecret({ bot, ...input }).pipe(Effect.mapError(botFailure));
      }),
  ),
  bot_react: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      yield* bots.react({ bot, stateId: input.state }).pipe(Effect.mapError(botFailure));
      return { playing: input.state };
    }),
  ),
  bot_pet_learn_motion: McpToolAccess.writes((input) =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const pets = yield* BotPets.BotPets;
      const job = yield* pets
        .learnMotion({ petId: input.petId ?? bot.pet, motion: input.motion.trim() })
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
  bot_list: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot, bots } = yield* callingBot;
      const listed = yield* bots.list().pipe(Effect.mapError(botFailure));
      return {
        bots: listed.bots
          .filter((other) => other.id !== bot.id)
          .map((other) => ({
            id: other.id,
            name: other.name,
            job: jobSummary(other.instructions),
            paused: other.paused,
          })),
      };
    }),
  ),
});
