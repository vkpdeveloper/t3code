import type { BotError } from "@t3tools/contracts/bot";
import { botSecretNameProblem } from "@t3tools/contracts/botSecrets";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as Effect from "effect/Effect";

import * as BotSecrets from "../../../bots/BotSecrets.ts";
import * as BotService from "../../../bots/BotService.ts";
import * as SecretRequests from "../../../secrets/SecretRequests.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import * as OrchestratorMcpService from "../../OrchestratorMcpService.ts";
import { BotSecretToolkit } from "./tools.ts";

const botFailure = (error: BotError) =>
  new OrchestratorMcpFailure({ code: "invalid_request", message: error.message });

/** The bot whose own thread is calling. */
const callingBot = Effect.gen(function* () {
  const scope = yield* McpInvocationContext.McpInvocationContext;
  if (scope.bots !== true)
    return yield* new OrchestratorMcpFailure({
      code: "capability_denied",
      message: "Bots is off on this machine. The user can turn it on in its Settings → Labs.",
    });
  const bot =
    scope.thread === undefined
      ? null
      : yield* (yield* BotService.BotService)
          .findByThreadId(scope.thread.threadId)
          .pipe(Effect.mapError(botFailure));
  if (bot === null)
    return yield* new OrchestratorMcpFailure({
      code: "invalid_request",
      message: "Only a bot's own thread can use this tool.",
    });
  return { bot, scope };
});

export const layer = McpToolAccess.toLayer(BotSecretToolkit, {
  bot_secret_names: McpToolAccess.readsAsCaller(() =>
    Effect.gen(function* () {
      const { bot } = yield* callingBot;
      const { secrets } = yield* (yield* BotSecrets.BotSecrets)
        .list(bot.id)
        .pipe(Effect.mapError(botFailure));
      return { names: secrets.map((secret) => secret.name) };
    }),
  ),
  // The user's answer goes from the card straight into the bot's secrets; the model gets a note.
  bot_request_secret: McpToolAccess.actsAsCaller((input) =>
    Effect.gen(function* () {
      const { bot, scope } = yield* callingBot;
      const problem = botSecretNameProblem(input.name);
      if (problem !== null)
        return yield* new OrchestratorMcpFailure({ code: "invalid_request", message: problem });
      const secrets = yield* BotSecrets.BotSecrets;
      const answered = yield* (yield* OrchestratorMcpService.OrchestratorMcpService).requestSecret(
        scope,
        { label: input.name, reason: input.reason },
      );
      if (answered.status === "declined")
        return {
          status: "declined" as const,
          note: "The user declined. Carry on without it.",
        };
      if (answered.status !== "saved" || !("secretRef" in answered))
        return {
          status: "not_answered" as const,
          note: "The user did not answer. Carry on without it and ask again in a later turn if you still need it.",
        };
      const value = yield* (yield* SecretRequests.SecretRequests)
        .consume({ ref: answered.secretRef, projectId: bot.projectId })
        .pipe(
          Effect.mapError(
            (error) =>
              new OrchestratorMcpFailure({ code: "orchestration_error", message: error.message }),
          ),
        );
      yield* secrets
        .set({ botId: bot.id, name: input.name, value })
        .pipe(Effect.mapError(botFailure));
      return {
        status: "saved" as const,
        note: `Saved as ${input.name}; no new session is needed. Use it as $${input.name}. If it is not set in a command, start that command with \`. ${secrets.envFile(bot.id)} &&\`.`,
      };
    }),
  ),
});
