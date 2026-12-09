import { type BotError, OrchestratorMcpFailure } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as BotService from "../../../bots/BotService.ts";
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

const firstLine = (text: string) => {
  const line = text.trim().split(/\r?\n/, 1)[0] ?? "";
  return line.length > 120 ? `${line.slice(0, 119)}…` : line;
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
        .sendBotMessage({ from: bot, to: input.to, text: input.text })
        .pipe(Effect.mapError(botFailure));
      return { deliveredTo: sent.bot.name };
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
            job: firstLine(other.instructions),
            paused: other.paused,
          })),
      };
    }),
  ),
});
