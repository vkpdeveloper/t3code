import { BotPetId, BotPetJobStatus, OrchestratorMcpFailure } from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { Tool, Toolkit } from "effect/ai";

import * as BotPets from "../../../bots/pets/BotPets.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";

export const BotPetsToolkit = Toolkit.make(
  Tool.make("bot_pet_learn_motion", {
    failure: OrchestratorMcpFailure,
    failureMode: "return",
    dependencies: [
      BotPets.BotPets,
      McpInvocationContext.McpInvocationContext,
      ThreadManagementService.ThreadManagementService,
    ],
    description:
      "Teach a bot's pet avatar a new motion, only when the user asks. Draws 4 new frames with Codex image generation in the background; the pet shows it once the job is ready, in a few minutes.",
    parameters: Schema.Struct({
      petId: BotPetId,
      motion: Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(80)).annotate({
        description: 'A short motion or emotion, e.g. "stretching" or "zoomies".',
      }),
    }),
    success: Schema.Struct({ jobId: Schema.String, status: BotPetJobStatus }),
  }).annotate(Tool.Destructive, false),
);
