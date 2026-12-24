import { TrimmedNonEmptyString } from "@t3tools/contracts/baseSchemas";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as McpSchema from "effect/ai/McpSchema";
import * as Tool from "effect/ai/Tool";
import * as Toolkit from "effect/ai/Toolkit";
import * as Schema from "effect/Schema";

import * as BotSecrets from "../../../bots/BotSecrets.ts";
import * as BotService from "../../../bots/BotService.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as SecretRequests from "../../../secrets/SecretRequests.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as OrchestratorMcpService from "../../OrchestratorMcpService.ts";

const common = {
  failure: OrchestratorMcpFailure,
  failureMode: "return" as const,
  dependencies: [
    McpInvocationContext.McpInvocationContext,
    ThreadManagementService.ThreadManagementService,
    BotService.BotService,
    BotSecrets.BotSecrets,
    SecretRequests.SecretRequests,
    OrchestratorMcpService.OrchestratorMcpService,
  ],
};

const BotSecretNamesTool = Tool.make("bot_secret_names", {
  ...common,
  description: "List the names of your secrets. Values are never shown.",
  success: Schema.Struct({ names: Schema.Array(Schema.String) }),
})
  .annotate(Tool.Title, "List secret names")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotRequestSecretTool = Tool.make("bot_request_secret", {
  ...common,
  description:
    "Ask the user for a secret you lack, in a private card. It is saved as one of your secrets, so you never ask for it again; you never see the value.",
  parameters: Schema.Struct({
    name: TrimmedNonEmptyString.annotate({ description: "Env var name, e.g. GITHUB_TOKEN." }),
    reason: TrimmedNonEmptyString.check(Schema.isMaxLength(300)).annotate({
      description: "One line: what it is for and where to get it.",
    }),
  }),
  success: Schema.Struct({
    status: Schema.Literals(["saved", "declined", "not_answered"]),
    note: Schema.String,
  }),
})
  .annotate(Tool.Title, "Ask for a secret")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

export const BotSecretToolkit = Toolkit.make(BotSecretNamesTool, BotRequestSecretTool);
