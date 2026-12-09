import {
  BOT_PET_SPECIES,
  BotAntiJobs,
  BotDailyRunCap,
  BotId,
  BotInstructions,
  BotMemoryNote,
  BotMemoryNoteId,
  BotName,
  BotPetId,
  ModelSelection,
  OrchestratorMcpFailure,
  OrchestratorMcpSchedule,
  ScheduledTaskId,
  ThreadId,
  TrimmedNonEmptyString,
} from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { McpSchema, Tool, Toolkit } from "effect/ai";

import * as BotService from "../../../bots/BotService.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";

const dependencies = [
  McpInvocationContext.McpInvocationContext,
  ThreadManagementService.ThreadManagementService,
  BotService.BotService,
];
const common = {
  failure: OrchestratorMcpFailure,
  failureMode: "return" as const,
  dependencies,
};

const CreateBotTool = Tool.make("create_bot", {
  ...common,
  description: `Make a bot: a long-lived agent with one thread, memory and optional routines, on this machine. Only when the user asked for one. \`pet\`: ${BOT_PET_SPECIES.join(", ")}. \`model\` defaults to this thread's. Routines run in the bot's thread with nobody watching.`,
  parameters: Schema.Struct({
    name: BotName,
    pet: BotPetId,
    instructions: BotInstructions.annotate({ description: "The bot's one job and its voice." }),
    antiJobs: Schema.optional(BotAntiJobs).annotate({ description: "What it must never do." }),
    model: Schema.optional(ModelSelection),
    routineModel: Schema.optional(ModelSelection).annotate({
      description: "A cheaper model for runs nobody watches.",
    }),
    dailyRunCap: Schema.optional(BotDailyRunCap).annotate({
      description: "Most unattended runs per day.",
    }),
    routines: Schema.optional(
      Schema.Array(
        Schema.Struct({
          title: TrimmedNonEmptyString,
          prompt: TrimmedNonEmptyString.annotate({ description: "What the bot does each run." }),
          schedule: OrchestratorMcpSchedule,
        }),
      ).check(Schema.isMaxLength(8)),
    ),
  }),
  success: Schema.Struct({
    botId: BotId,
    name: Schema.String,
    threadId: ThreadId,
    link: Schema.String,
    routines: Schema.Array(
      Schema.Struct({
        scheduledTaskId: ScheduledTaskId,
        title: Schema.String,
        nextRunAt: Schema.NullOr(Schema.String),
        webhookUrl: Schema.optional(Schema.String),
      }),
    ),
  }),
})
  .annotate(Tool.Title, "Make a bot")
  .annotate(Tool.Destructive, true)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenWhileBotsOff);

const BotRememberTool = Tool.make("bot_remember", {
  ...common,
  description: "Save a short note to your bot memory, for later runs. One fact per note.",
  parameters: Schema.Struct({ text: TrimmedNonEmptyString }),
  success: Schema.Struct({ note: BotMemoryNote }),
})
  .annotate(Tool.Title, "Remember")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotForgetTool = Tool.make("bot_forget", {
  ...common,
  description: "Delete one note from your bot memory by `noteId`.",
  parameters: Schema.Struct({ noteId: BotMemoryNoteId }),
  success: Schema.Struct({ remaining: Schema.Number }),
})
  .annotate(Tool.Title, "Forget")
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotMemoryReadTool = Tool.make("bot_memory_read", {
  ...common,
  description: "Read every note in your bot memory, oldest first.",
  parameters: Schema.Struct({}),
  success: Schema.Struct({ notes: Schema.Array(BotMemoryNote) }),
})
  .annotate(Tool.Title, "Read memory")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotStayQuietTool = Tool.make("bot_stay_quiet", {
  ...common,
  description:
    "In a run nobody asked for, mark it as having nothing for the user: it then shows no message and no unread count. End the turn after it.",
  parameters: Schema.Struct({
    reason: TrimmedNonEmptyString.check(Schema.isMaxLength(300)).annotate({
      description: "Why, in a few words. Shown in your activity log.",
    }),
  }),
  success: Schema.Struct({ quiet: Schema.Literal(true) }),
})
  .annotate(Tool.Title, "Stay quiet")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotMessageTool = Tool.make("bot_message", {
  ...common,
  description:
    "Send a message to another bot on this machine, by name or id from `bot_list`. It arrives in that bot's thread as from you. A pair may exchange only a few per hour.",
  parameters: Schema.Struct({
    to: TrimmedNonEmptyString,
    text: TrimmedNonEmptyString,
  }),
  success: Schema.Struct({ deliveredTo: Schema.String }),
})
  .annotate(Tool.Title, "Message a bot")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotListTool = Tool.make("bot_list", {
  ...common,
  description: "List the other bots on this machine: id, name and one-line job.",
  parameters: Schema.Struct({}),
  success: Schema.Struct({
    bots: Schema.Array(
      Schema.Struct({
        id: BotId,
        name: Schema.String,
        job: Schema.String,
        paused: Schema.Boolean,
      }),
    ),
  }),
})
  .annotate(Tool.Title, "List bots")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

export const BotToolkit = Toolkit.make(
  CreateBotTool,
  BotRememberTool,
  BotForgetTool,
  BotMemoryReadTool,
  BotStayQuietTool,
  BotMessageTool,
  BotListTool,
);
