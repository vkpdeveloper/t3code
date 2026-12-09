import { OrchestratorMcpFailure } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as BotPets from "../../../bots/pets/BotPets.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import { BotPetsToolkit } from "./tools.ts";

const invalid = (error: { readonly message: string }) =>
  Effect.fail(new OrchestratorMcpFailure({ code: "invalid_request", message: error.message }));

export const layer = McpToolAccess.toLayer(BotPetsToolkit, {
  bot_pet_learn_motion: McpToolAccess.writes(({ petId, motion }) =>
    Effect.gen(function* () {
      const pets = yield* BotPets.BotPets;
      const job = yield* pets.learnMotion({ petId, motion: motion.trim() }).pipe(
        Effect.catchTags({
          ImageGenerationUnavailableError: (error) =>
            Effect.fail(
              new OrchestratorMcpFailure({ code: "provider_unavailable", message: error.message }),
            ),
          BotPetNotFoundError: invalid,
          BotPetLearnedStateLimitError: invalid,
          BotPetStorageError: (error) =>
            Effect.fail(
              new OrchestratorMcpFailure({ code: "orchestration_error", message: error.message }),
            ),
        }),
      );
      return { jobId: job.id, status: job.status };
    }),
  ),
});
