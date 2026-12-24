import {
  BotId,
  BotMemoryNoteId,
  MessageId,
  EnvironmentId,
  RuntimeRequestId,
  ScheduledTaskId,
  ThreadId,
  TrimmedNonEmptyString,
} from "@t3tools/contracts/baseSchemas";
import {
  BOT_MEMORY_MAX_NOTES,
  BOT_MEMORY_NOTE_MAX_LENGTH,
  BOT_OK_DETAIL_MAX_LENGTH,
  BOT_OK_TITLE_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  BOT_REPLY_CHOICE_MAX_LENGTH,
  BOT_REPLY_CHOICES_MAX,
  BOT_TAG_TEXT_MAX_LENGTH,
  BotAntiJobs,
  BotDailyRunCap,
  BotInstructions,
  BotMemoryNote,
  BotName,
  BotSkillName,
  BotVoice,
  BotWatchGoal,
} from "@t3tools/contracts/bot";
import {
  BUILT_IN_BOT_PET_IDS,
  BotPetId,
  BotPetJobStatus,
  BotPetMood,
  BotPetStateId,
} from "@t3tools/contracts/botPets";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import {
  OrchestratorMcpFailure,
  OrchestratorMcpSchedule,
} from "@t3tools/contracts/orchestratorMcp";
import * as McpSchema from "effect/ai/McpSchema";
import * as Tool from "effect/ai/Tool";
import * as Toolkit from "effect/ai/Toolkit";
import * as Schema from "effect/Schema";

import * as BotService from "../../../bots/BotService.ts";
import { BOT_APPROVAL_CHOICES } from "../../../bots/botRequests.ts";
import * as BotPets from "../../../bots/pets/BotPets.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import { McpAttachmentInput } from "../attachment/input.ts";
import {
  BotPeerAnswerRequestTool,
  BotPeerAnswerTool,
  BotPeerGiveSecretTool,
  BotPeerListTool,
  BotPeerMessageTool,
  BotPeerNoteTool,
  BotPeerTagTool,
  BotPeerWakeTool,
} from "./peerTools.ts";

const dependencies = [
  McpInvocationContext.McpInvocationContext,
  ThreadManagementService.ThreadManagementService,
  BotService.BotService,
  BotPets.BotPets,
];
const common = {
  failure: OrchestratorMcpFailure,
  failureMode: "return" as const,
  dependencies,
};

// Claude Code defers MCP tools behind ToolSearch, a model step of its own. These are the ones bots
// use in most runs.
const LOADED_UP_FRONT = { "anthropic/alwaysLoad": true };

/** Loaded up front in bot threads only: almost every bot run uses them, other threads rarely do. */
export const BOT_THREAD_LOADED_TOOLS: ReadonlySet<unknown> = new Set([
  "t3_thread_read",
  "t3_thread_send",
]);

const BotFiles = Schema.Array(TrimmedNonEmptyString)
  .check(Schema.isMinLength(1), Schema.isMaxLength(8))
  .annotate({
    description:
      "Paths in your folder (relative to it or absolute), or attachments saved for your thread.",
  });

const CreateBotTool = Tool.make("create_bot", {
  ...common,
  description: `Make a bot: a long-lived agent with one thread, memory and optional routines, on this machine. Only when the user asked for one. \`pet\`: ${BUILT_IN_BOT_PET_IDS.join(", ")}, or a custom pet's id. \`model\` defaults to this thread's. Routines run in the bot's thread with nobody watching.`,
  parameters: Schema.Struct({
    name: BotName,
    pet: BotPetId,
    instructions: BotInstructions.annotate({ description: "The bot's one job." }),
    voice: Schema.optional(BotVoice).annotate({
      description: "How it talks: a `preset`, `custom` words, or both.",
    }),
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
  description: `Save a note to your bot memory, for later runs. One fact per note, at most ${BOT_MEMORY_NOTE_MAX_LENGTH} characters; you can keep ${BOT_MEMORY_MAX_NOTES}. When a fact changed, pass its \`noteId\` to replace that note.`,
  parameters: Schema.Struct({
    text: TrimmedNonEmptyString,
    noteId: Schema.optionalKey(BotMemoryNoteId),
  }),
  success: Schema.Struct({ note: BotMemoryNote }),
})
  .annotate(Tool.Title, "Remember")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Meta, LOADED_UP_FRONT)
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

const BotClearChatTool = Tool.make("bot_clear_chat", {
  ...common,
  description:
    "Clear your whole chat when the user asks you to forget everything or start over. It clears after this turn; memory notes stay.",
  success: Schema.Struct({ clearsAfterThisTurn: Schema.Literal(true) }),
})
  .annotate(Tool.Title, "Clear chat")
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotMemoryReadTool = Tool.make("bot_memory_read", {
  ...common,
  description: "Read every note in your bot memory, oldest first.",
  success: Schema.Struct({ notes: Schema.Array(BotMemoryNote) }),
})
  .annotate(Tool.Title, "Read memory")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotSkillUseTool = Tool.make("bot_skill_use", {
  ...common,
  description:
    "Open one of your skills before you use it, every time, even if you used it earlier in this chat: returns its SKILL.md and folders and counts the use the user sees.",
  parameters: Schema.Struct({
    name: BotSkillName.annotate({ description: "The skill's folder name." }),
  }),
  success: Schema.Struct({
    instructions: Schema.String.annotate({ description: "Its SKILL.md." }),
    folder: Schema.String.annotate({ description: "Its scripts and files." }),
    dataFolder: Schema.String.annotate({
      description: "Where it keeps its data. It may not exist yet.",
    }),
    uses: Schema.Number,
  }),
})
  .annotate(Tool.Title, "Use a skill")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotSetReasoningTool = Tool.make("bot_set_reasoning", {
  ...common,
  description:
    "Change how hard you think, up to the user's limit. A level above your model's default carries the request you are answering on in a new turn, then your chat goes back. A lower level, or `default`, stays until you change it.",
  parameters: Schema.Struct({
    level: Schema.Literals(["default", ...BOT_REASONING_LEVELS]),
  }),
  success: Schema.Struct({ level: Schema.String, limit: Schema.String, next: Schema.String }),
})
  .annotate(Tool.Title, "Set reasoning")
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
  .annotate(Tool.Meta, LOADED_UP_FRONT)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotOfferChoicesTool = Tool.make("bot_offer_choices", {
  ...common,
  description: `Show 1 to ${BOT_REPLY_CHOICES_MAX} answers to tap under the message this turn ends with. A tap sends that text as the user's reply. Call it first, then write the message with your question.`,
  parameters: Schema.Struct({
    choices: Schema.Array(
      TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_REPLY_CHOICE_MAX_LENGTH)),
    ).check(Schema.isMinLength(1), Schema.isMaxLength(BOT_REPLY_CHOICES_MAX)),
  }),
  success: Schema.Struct({ offered: Schema.Array(Schema.String) }),
})
  .annotate(Tool.Title, "Offer answers")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Meta, LOADED_UP_FRONT)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotMessageTool = Tool.make("bot_message", {
  ...common,
  description:
    "Ask another bot, here or on a linked machine, by name or id from `bot_list`, only when you need something from it or it must know something to do its job; never to thank, acknowledge or chat. It works in its own thread; its reply comes back to your thread as an answer, which wakes you. `files` go with it as attachments. End your turn after sending.",
  parameters: Schema.Struct({
    to: TrimmedNonEmptyString,
    machine: Schema.optional(TrimmedNonEmptyString).annotate({
      description: "For a bot on a linked machine, its `machine` from `bot_list`.",
    }),
    text: TrimmedNonEmptyString,
    files: Schema.optional(BotFiles),
  }),
  success: Schema.Struct({ deliveredTo: Schema.String, machine: Schema.optional(Schema.String) }),
})
  .annotate(Tool.Title, "Message a bot")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotListTool = Tool.make("bot_list", {
  ...common,
  description:
    "List the other bots and what each does, here and on linked machines (those have `machine`).",
  success: Schema.Struct({
    bots: Schema.Array(
      Schema.Struct({
        id: BotId,
        name: Schema.String,
        pet: BotPetId,
        job: Schema.String,
        paused: Schema.Boolean,
        machine: Schema.optional(Schema.String),
      }),
    ),
    unreachableMachines: Schema.optional(
      Schema.Array(Schema.Struct({ machine: Schema.String, reason: Schema.String })),
    ),
  }),
})
  .annotate(Tool.Title, "List bots")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotSessionStatus = Schema.Literals([
  "working",
  "needs-input",
  "finished",
  "failed",
  "stopped",
  "set-aside",
  "user-message",
  "lost-contact",
  "idle",
  "gone",
]);

const BotWatchThreadTool = Tool.make("bot_watch_thread", {
  ...common,
  description:
    "Be woken when a thread finishes, fails, is stopped, needs input or the user steps in, here or on a linked machine; never poll one with a routine. Threads you start are watched already; `watch: false` stops until it gets new work, with `userAsked: true` for good. Archiving, settling or a quiet day without a goal ends a watch. `goal`: follow up until met; empty clears. `all: true` wakes you when a session here fails or needs the user, batched; `all: false` stops.",
  parameters: Schema.Struct({
    threadId: Schema.optional(ThreadId),
    // Not the forwarding target: the watch is kept here and reads the thread over the link.
    environmentId: Schema.optional(
      EnvironmentId.annotate({ description: "For a thread on a linked machine." }),
    ),
    watch: Schema.optional(Schema.Boolean),
    userAsked: Schema.optional(Schema.Boolean),
    goal: Schema.optional(BotWatchGoal),
    all: Schema.optional(Schema.Boolean),
  }),
  success: Schema.Struct({
    threadId: Schema.optional(ThreadId),
    title: Schema.optional(Schema.String),
    machine: Schema.optional(Schema.String),
    watching: Schema.Boolean,
    watchingAll: Schema.optional(Schema.Boolean),
  }),
})
  .annotate(Tool.Title, "Watch a thread")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Meta, LOADED_UP_FRONT)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotReplyInThreadTool = Tool.make("bot_reply_in_thread", {
  ...common,
  description:
    "Answer the user in the thread they tagged you in; they read it there, its agent does not. `send` tells its agent something for you. `watch: true` watches it (with their `goal`); report later in your own chat.",
  parameters: Schema.Struct({
    text: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_TAG_TEXT_MAX_LENGTH)),
    send: Schema.optional(TrimmedNonEmptyString),
    watch: Schema.optional(Schema.Boolean),
    goal: Schema.optional(BotWatchGoal),
  }),
  success: Schema.Struct({ posted: Schema.Literal(true) }),
})
  .annotate(Tool.Title, "Answer in the tagged thread")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotSessionsTool = Tool.make("bot_sessions", {
  ...common,
  description: "List the sessions you started or watch here, newest first, with their status.",
  success: Schema.Struct({
    sessions: Schema.Array(
      Schema.Struct({
        threadId: ThreadId,
        title: Schema.String,
        link: Schema.String,
        status: BotSessionStatus,
        environmentId: Schema.optional(EnvironmentId),
        watching: Schema.Boolean,
        startedAt: Schema.String,
      }),
    ),
  }),
})
  .annotate(Tool.Title, "List sessions")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotAnswerFilesTool = Tool.make("bot_answer_files", {
  ...common,
  description:
    "In a run another bot asked for, add files to the answer it gets back when the run ends.",
  parameters: Schema.Struct({ files: BotFiles }),
  success: Schema.Struct({ added: Schema.Number }),
})
  .annotate(Tool.Title, "Add files to the answer")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotAttachFilesTool = Tool.make("bot_attach_files", {
  ...common,
  description:
    "Turn files into `attachments` for `t3_thread_launch` or `t3_thread_send_attachments` on this machine. Use them within a day.",
  parameters: Schema.Struct({ files: BotFiles }),
  success: Schema.Struct({ attachments: Schema.Array(McpAttachmentInput) }),
})
  .annotate(Tool.Title, "Attach files")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotSaveThreadFilesTool = Tool.make("bot_save_thread_files", {
  ...common,
  description:
    "Copy the files attached in a session you started or watch here into your artifacts folder, all or those named.",
  parameters: Schema.Struct({
    threadId: ThreadId,
    names: Schema.optional(Schema.Array(TrimmedNonEmptyString)),
  }),
  success: Schema.Struct({
    saved: Schema.Array(Schema.Struct({ name: Schema.String, path: Schema.String })),
  }),
})
  .annotate(Tool.Title, "Save a session's files")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotAnswerRequestTool = Tool.make("bot_answer_request", {
  ...common,
  description:
    "Answer the approval or question a session you watch waits on, if the user's instructions allow: `decision` for an approval, `answers` (question id to answer) for a question.",
  parameters: Schema.Struct({
    threadId: ThreadId,
    requestId: Schema.optional(RuntimeRequestId).annotate({
      description: "Defaults to its open one.",
    }),
    decision: Schema.optional(Schema.Literals(BOT_APPROVAL_CHOICES)),
    answers: Schema.optional(
      Schema.Record(Schema.String, Schema.Union([Schema.String, Schema.Array(Schema.String)])),
    ),
  }),
  success: Schema.Struct({ logged: Schema.String }),
})
  .annotate(Tool.Title, "Answer a session's request")
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotGiveSecretTool = Tool.make("bot_give_secret", {
  ...common,
  description:
    "Fill the secret request a session you watch waits on with your secrets by name, if the user's instructions allow: `secret` names one; `fields` maps each field to a name.",
  parameters: Schema.Struct({
    threadId: ThreadId,
    secret: Schema.optional(TrimmedNonEmptyString),
    fields: Schema.optional(Schema.Record(Schema.String, TrimmedNonEmptyString)),
  }),
  success: Schema.Struct({ logged: Schema.String }),
})
  .annotate(Tool.Title, "Give a session a secret")
  .annotate(Tool.Destructive, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotReactTool = Tool.make("bot_react", {
  ...common,
  description: "Play one of your pet's states or learned motions for a few seconds.",
  parameters: Schema.Struct({ state: BotPetStateId }),
  success: Schema.Struct({
    playing: Schema.optional(Schema.String),
    skipped: Schema.optional(Schema.String),
  }),
})
  .annotate(Tool.Title, "React")
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Meta, LOADED_UP_FRONT)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotWatchScreenTool = Tool.make("bot_watch_screen", {
  ...common,
  description:
    "Turn watching the user's screen on or off. It only works while the user has your pet out on their desktop. Use it when the user asks you to watch them or to stop.",
  parameters: Schema.Struct({ on: Schema.Boolean }),
  success: Schema.Struct({ watching: Schema.Boolean }),
})
  .annotate(Tool.Title, "Watch the screen")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotReactMessageTool = Tool.make("bot_react_message", {
  ...common,
  description:
    "Put one emoji on a message in your chat, by default the user's latest. Enough on its own for a thanks.",
  parameters: Schema.Struct({
    messageId: Schema.optional(MessageId),
    emoji: TrimmedNonEmptyString,
  }),
  success: Schema.Struct({ reacted: Schema.String }),
})
  .annotate(Tool.Title, "React to a message")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotAskOkTool = Tool.make("bot_ask_ok", {
  ...common,
  description:
    "Ask the user to approve one action you prepared, as a card with Do it and Not now. Do it wakes you with `approved: <title>`; Not now is final for today. With `routine`, Do it makes that routine. End your turn after.",
  parameters: Schema.Struct({
    title: TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_OK_TITLE_MAX_LENGTH)).annotate({
      description: 'What you will do, e.g. "Merge PR #42".',
    }),
    detail: Schema.optional(
      TrimmedNonEmptyString.check(Schema.isMaxLength(BOT_OK_DETAIL_MAX_LENGTH)),
    ),
    link: Schema.optional(
      TrimmedNonEmptyString.annotate({ description: "A thread link or pull request URL." }),
    ),
    routine: Schema.optional(
      Schema.Struct({
        prompt: TrimmedNonEmptyString,
        at: TrimmedNonEmptyString.check(Schema.isPattern(/^([01]?\d|2[0-3]):[0-5]\d$/)).annotate({
          description: "HH:MM",
        }),
        weekdays: Schema.optional(
          Schema.Array(Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 6 }))).annotate({
            description: "0 is Sunday. Default: every day.",
          }),
        ),
      }),
    ),
  }),
  success: Schema.Struct({ asked: Schema.Literal(true) }),
})
  .annotate(Tool.Title, "Ask for an OK")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotPetLearnMotionTool = Tool.make("bot_pet_learn_motion", {
  ...common,
  description:
    "Teach your pet avatar a new motion, only when the user asks. Codex draws it in the background in a few minutes; `bot_pet_jobs` shows how it is going, then `bot_react` can play it.",
  parameters: Schema.Struct({
    motion: Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(80)).annotate({
      description: 'A short motion or emotion, e.g. "stretching" or "zoomies".',
    }),
    petId: Schema.optional(BotPetId).annotate({ description: "Defaults to your own pet." }),
    moods: Schema.optional(Schema.Array(BotPetMood)),
  }),
  success: Schema.Struct({ jobId: Schema.String, status: BotPetJobStatus }),
})
  .annotate(Tool.Title, "Teach a motion")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotPetCancelMotionTool = Tool.make("bot_pet_cancel_motion", {
  ...common,
  description:
    "Stop your pet's queued or drawing motions when the user asks. A `jobId` from `bot_pet_learn_motion` stops just that one.",
  parameters: Schema.Struct({ jobId: Schema.optional(Schema.String) }),
  success: Schema.Struct({
    cancelled: Schema.Array(Schema.Struct({ jobId: Schema.String, motion: Schema.String })),
  }),
})
  .annotate(Tool.Title, "Stop learning a motion")
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

const BotPetJobsTool = Tool.make("bot_pet_jobs", {
  ...common,
  description:
    "Your pet's drawings: waiting, drawing, done or failed, what draws them, and why one failed. Use it when the user asks how a drawing is going or why it failed.",
  success: Schema.Struct({
    jobs: Schema.Array(
      Schema.Struct({
        jobId: Schema.String,
        kind: Schema.Literals(["create-pet", "learn-motion"]),
        label: Schema.String,
        status: BotPetJobStatus,
        imagesDrawn: Schema.String,
        drawnWith: Schema.optional(Schema.String),
        failure: Schema.optional(Schema.String),
        failureDetail: Schema.optional(Schema.String),
      }),
    ),
  }),
})
  .annotate(Tool.Title, "Pet drawings")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.botThreadsOnly);

export const BotToolkit = Toolkit.make(
  CreateBotTool,
  BotRememberTool,
  BotForgetTool,
  BotClearChatTool,
  BotMemoryReadTool,
  BotSkillUseTool,
  BotSetReasoningTool,
  BotStayQuietTool,
  BotOfferChoicesTool,
  BotMessageTool,
  BotListTool,
  BotWatchThreadTool,
  BotReplyInThreadTool,
  BotSessionsTool,
  BotAnswerFilesTool,
  BotAttachFilesTool,
  BotSaveThreadFilesTool,
  BotAnswerRequestTool,
  BotGiveSecretTool,
  BotReactTool,
  BotReactMessageTool,
  BotWatchScreenTool,
  BotAskOkTool,
  BotPetLearnMotionTool,
  BotPetCancelMotionTool,
  BotPetJobsTool,
  BotPeerListTool,
  BotPeerMessageTool,
  BotPeerAnswerRequestTool,
  BotPeerAnswerTool,
  BotPeerGiveSecretTool,
  BotPeerTagTool,
  BotPeerWakeTool,
  BotPeerNoteTool,
);
