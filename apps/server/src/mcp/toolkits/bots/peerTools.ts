import {
  BotId,
  BotName,
  BotPetId,
  OrchestratorMcpFailure,
  TrimmedNonEmptyString,
} from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { McpSchema, Tool } from "effect/ai";

import * as AssetSigner from "../../../assets/AssetSigner.ts";
import * as PendingUploadOwners from "../../../assets/PendingUploadOwners.ts";
import * as BotService from "../../../bots/BotService.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import { McpAttachmentInput } from "../attachment/input.ts";

/*
 * What a linked environment calls here for its bots to reach the bots here (`RemoteBots` there).
 * No agent is offered these; the machine there stays in charge of its bots through them.
 */
const peer = {
  failure: OrchestratorMcpFailure,
  failureMode: "return" as const,
  dependencies: [
    McpInvocationContext.McpInvocationContext,
    ThreadManagementService.ThreadManagementService,
    BotService.BotService,
    AssetSigner.AssetSigner,
    PendingUploadOwners.PendingUploadOwners,
  ],
};

export const BOT_PEER_ANSWER_MAX_WAIT_MS = 45_000;

export const BotPeerListTool = Tool.make("bot_peer_list", {
  ...peer,
  description: "The bots here, for a linked environment's bots.",
  success: Schema.Struct({
    bots: Schema.Array(
      Schema.Struct({
        id: BotId,
        name: Schema.String,
        pet: BotPetId,
        job: Schema.String,
        paused: Schema.Boolean,
      }),
    ),
  }),
})
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerMessageTool = Tool.make("bot_peer_message", {
  ...peer,
  description:
    "Deliver a linked environment's bot's request to a bot here. `files` are pending uploads from `t3_attachment_prepare_upload`. Collect the answer with `bot_peer_answer`.",
  parameters: Schema.Struct({
    from: BotName,
    to: TrimmedNonEmptyString,
    text: TrimmedNonEmptyString,
    files: Schema.optional(Schema.Array(McpAttachmentInput).check(Schema.isMaxLength(8))),
  }),
  success: Schema.Struct({ requestId: TrimmedNonEmptyString, deliveredTo: Schema.String }),
})
  .annotate(Tool.Destructive, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerAnswerTool = Tool.make("bot_peer_answer", {
  ...peer,
  description:
    "Wait up to `timeoutMs` for the answer to a `bot_peer_message` request. Each file's `url` is a download path on this server.",
  parameters: Schema.Struct({
    requestId: TrimmedNonEmptyString,
    timeoutMs: Schema.optional(
      Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: BOT_PEER_ANSWER_MAX_WAIT_MS })),
    ),
  }),
  success: Schema.Union([
    Schema.Struct({ status: Schema.Literal("working") }),
    Schema.Struct({
      status: Schema.Literal("answered"),
      text: Schema.String,
      files: Schema.Array(Schema.Struct({ name: Schema.String, url: Schema.String })),
    }),
  ]),
})
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);
