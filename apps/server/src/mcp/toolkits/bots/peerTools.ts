import {
  BotId,
  PositiveInt,
  RuntimeRequestId,
  ThreadId,
  TrimmedNonEmptyString,
} from "@t3tools/contracts/baseSchemas";
import { BOT_TAG_TEXT_MAX_LENGTH, BotName } from "@t3tools/contracts/bot";
import { BotPetId } from "@t3tools/contracts/botPets";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as McpSchema from "effect/ai/McpSchema";
import * as Tool from "effect/ai/Tool";
import * as Schema from "effect/Schema";

import * as AssetSigner from "../../../assets/AssetSigner.ts";
import * as PendingUploadOwners from "../../../assets/PendingUploadOwners.ts";
import { BOT_APPROVAL_CHOICES } from "../../../bots/botRequests.ts";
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
    /** How many bot requests deep it goes, for the limits here; 1 when left out. */
    depth: Schema.optional(PositiveInt),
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
      /** For a `bot_peer_tag` request: what the bot asks the thread's machine to do there. */
      tag: Schema.optional(
        Schema.Struct({
          failed: Schema.Boolean,
          send: Schema.optional(Schema.String),
          watch: Schema.optional(Schema.Struct({ goal: Schema.NullOr(Schema.String) })),
        }),
      ),
    }),
  ]),
})
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerTagTool = Tool.make("bot_peer_tag", {
  ...peer,
  description:
    "Deliver the user's tag of a bot here in a linked environment's thread, with that thread's latest messages. Collect the answer with `bot_peer_answer`.",
  parameters: Schema.Struct({
    to: TrimmedNonEmptyString,
    threadId: ThreadId,
    title: Schema.String,
    excerpt: Schema.String,
    text: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_TAG_TEXT_MAX_LENGTH)),
  }),
  success: Schema.Struct({
    requestId: TrimmedNonEmptyString,
    deliveredTo: Schema.String,
    pet: Schema.String,
    botThreadId: ThreadId,
  }),
})
  .annotate(Tool.Destructive, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerWakeTool = Tool.make("bot_peer_wake", {
  ...peer,
  description:
    "Tell a bot here that a thread it watches in a linked environment changed. A repeated `id` is dropped, so a retry wakes it once.",
  parameters: Schema.Struct({
    id: Schema.optional(TrimmedNonEmptyString),
    to: TrimmedNonEmptyString,
    text: TrimmedNonEmptyString,
  }),
  success: Schema.Struct({ woke: Schema.Literal(true) }),
})
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerAnswerRequestTool = Tool.make("bot_peer_answer_request", {
  ...peer,
  description:
    "Answer the approval or question a thread here waits on, for a linked environment's bot that watches it.",
  parameters: Schema.Struct({
    threadId: ThreadId,
    requestId: Schema.optional(RuntimeRequestId),
    decision: Schema.optional(Schema.Literals(BOT_APPROVAL_CHOICES)),
    answers: Schema.optional(
      Schema.Record(Schema.String, Schema.Union([Schema.String, Schema.Array(Schema.String)])),
    ),
  }),
  success: Schema.Struct({ logged: Schema.String }),
})
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerGiveSecretTool = Tool.make("bot_peer_give_secret", {
  ...peer,
  description:
    "Fill the secret request a thread here waits on with values a linked environment's bot that watches it sent: `secret`, or `fields` (field name to value).",
  parameters: Schema.Struct({
    threadId: ThreadId,
    secret: Schema.optional(TrimmedNonEmptyString),
    fields: Schema.optional(Schema.Record(Schema.String, TrimmedNonEmptyString)),
  }),
  success: Schema.Struct({ title: Schema.String }),
})
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);

export const BotPeerNoteTool = Tool.make("bot_peer_note", {
  ...peer,
  description:
    "Post a linked environment's bot's note in a thread here: the user's tag, or the bot's answer. Its agent never reads it.",
  parameters: Schema.Struct({
    threadId: ThreadId,
    name: BotName,
    pet: Schema.String,
    author: Schema.Literals(["user", "bot"]),
    /** Omitted for an answer that only ends the tag's wait. */
    text: Schema.optional(Schema.String),
    outcome: Schema.optional(Schema.Literals(["answered", "failed"])),
  }),
  success: Schema.Struct({ noteId: Schema.NullOr(Schema.String) }),
})
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.linkedCallersOnly);
