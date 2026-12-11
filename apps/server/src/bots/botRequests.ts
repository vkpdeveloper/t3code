import {
  type Bot,
  BotError,
  CommandId,
  type OrchestrationV2ThreadShell,
  type OrchestrationV2TurnItem,
  type ProviderApprovalDecision,
  type RuntimeRequestId,
  type SecretRequestAnswerInput,
  type ThreadId,
} from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import type * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import type * as SecretRequests from "../secrets/SecretRequests.ts";
import type * as BotSecrets from "./BotSecrets.ts";
import type * as BotStore from "./BotStore.ts";

/**
 * A bot answering what a session it watches waits on: an approval, a question, or a secret card.
 * What it may answer is the user's call, written in the bot's instructions. Here it may act only
 * in threads it watches, each answer is logged, and a secret goes by name from the bot's store
 * into the card as the user's typed value would; its value never reaches the model or a log.
 */

export const BOT_APPROVAL_CHOICES = ["approve", "approve_for_session", "deny"] as const;
export type BotApprovalChoice = (typeof BOT_APPROVAL_CHOICES)[number];

const DECISIONS = {
  approve: "accept",
  approve_for_session: "acceptForSession",
  deny: "decline",
} as const satisfies Record<BotApprovalChoice, ProviderApprovalDecision>;
// What clients offer when the provider names no options.
const DEFAULT_DECISIONS: ReadonlyArray<ProviderApprovalDecision> = [
  "cancel",
  "decline",
  "acceptForSession",
  "accept",
];
const LOGGED_TEXT_MAX_LENGTH = 120;

type SecretRequestItem = Extract<OrchestrationV2TurnItem, { readonly type: "secret_request" }>;

const botError = (message: string, botId: Bot["id"], cause?: unknown) =>
  new BotError({ message, botId, ...(cause === undefined ? {} : { cause }) });

const clip = (text: string) => {
  const line = text.trim().split("\n")[0]?.trim() ?? "";
  return line.length > LOGGED_TEXT_MAX_LENGTH
    ? `${line.slice(0, LOGGED_TEXT_MAX_LENGTH - 1)}…`
    : line;
};

/** What a watched session's pending secret card asks for, by label and field names only. */
export const pendingSecretWakeNote = Effect.fn("BotService.pendingSecretWakeNote")(function* (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  shell: Pick<OrchestrationV2ThreadShell, "id" | "pendingRuntimeRequest">,
) {
  const pending = shell.pendingRuntimeRequest;
  if (pending?.userOnly !== true) return "";
  const records = yield* threads
    .getThreadRecords(shell.id, ["turnItems"], {
      turnItemTypes: ["secret_request"],
      messageRoles: [],
    })
    .pipe(Effect.orElseSucceed(() => null));
  // A secret card shows in the shell under its turn item's id.
  const cardId: string = pending.id;
  const item = records?.turnItems.find((candidate) => candidate.id === cardId);
  if (item?.type !== "secret_request" || item.secretStatus !== "pending") return "";
  const fields =
    item.fields === undefined
      ? ""
      : ` with fields ${item.fields.map((field) => `\`${field.name}\` (${field.label})`).join(", ")}`;
  return `\n\nIt is waiting on a secret card, not a question: "${item.label}"${fields}. Secret cards never show in \`t3_pending_request\`. If the user's instructions or the goal allow it, fill it now with \`bot_give_secret\` (\`bot_secret_names\` lists yours); otherwise tell the user.`;
});

/** What a session's open question or approval asks, for the wake that tells the bot about it. */
export const pendingRequestText = Effect.fn("BotService.pendingRequestText")(function* (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  shell: Pick<OrchestrationV2ThreadShell, "id" | "pendingRuntimeRequest">,
) {
  const pending = shell.pendingRuntimeRequest;
  if (pending === null || pending.userOnly === true) return undefined;
  const records = yield* threads
    .getThreadRecords(shell.id, ["turnItems"], {
      turnItemTypes: ["approval_request", "user_input_request"],
      messageRoles: [],
    })
    .pipe(Effect.orElseSucceed(() => null));
  const item = records?.turnItems.find(
    (candidate) =>
      (candidate.type === "approval_request" || candidate.type === "user_input_request") &&
      candidate.requestId === pending.id,
  );
  if (item?.type === "approval_request") return item.prompt ?? item.title ?? undefined;
  if (item?.type === "user_input_request")
    return item.questions.map((question) => question.question).join(" / ");
  return undefined;
});

export function makeBotRequests(services: {
  readonly store: BotStore.BotStore["Service"];
  readonly threads: ThreadManagementService.ThreadManagementService["Service"];
  readonly secrets: BotSecrets.BotSecrets["Service"];
  readonly secretRequests: SecretRequests.SecretRequests["Service"];
}) {
  const { store, threads, secrets, secretRequests } = services;

  const watchedSession = Effect.fn("BotService.watchedSession")(function* (
    bot: Bot,
    threadId: ThreadId,
  ) {
    const watched = (bot.sessions ?? []).some(
      (session) => session.threadId === threadId && session.watching,
    );
    if (!watched)
      return yield* botError(
        "You can only answer in a session you watch. Tell the user what it needs instead.",
        bot.id,
      );
    const shell = yield* threads
      .getThreadShell(threadId)
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", bot.id, cause)));
    if (shell === null || shell.deletedAt !== null)
      return yield* botError("That session is gone.", bot.id);
    return shell;
  });

  const answerRequest = Effect.fn("BotService.answerRequest")(function* (input: {
    readonly bot: Bot;
    readonly threadId: ThreadId;
    readonly requestId?: RuntimeRequestId | undefined;
    readonly decision?: BotApprovalChoice | undefined;
    readonly answers?: Readonly<Record<string, string | ReadonlyArray<string>>> | undefined;
  }) {
    const { bot } = input;
    yield* Effect.annotateCurrentSpan({
      "bot.id": bot.id,
      "orchestration_v2.thread_id": input.threadId,
    });
    const shell = yield* watchedSession(bot, input.threadId);
    const records = yield* threads
      .getThreadRecords(input.threadId, ["runtimeRequests", "turnItems"], {
        turnItemTypes: ["approval_request", "user_input_request", "secret_request"],
        messageRoles: [],
      })
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", bot.id, cause)));
    const requestId: string | undefined = input.requestId ?? shell.pendingRuntimeRequest?.id;
    const request = records.runtimeRequests.find(
      (candidate) => candidate.id === requestId && candidate.status === "pending",
    );
    if (request === undefined) {
      const secretCard = records.turnItems.some(
        (item) =>
          item.id === requestId &&
          item.type === "secret_request" &&
          item.secretStatus === "pending",
      );
      return yield* botError(
        secretCard
          ? "That is a secret request: fill it with `bot_give_secret`."
          : "That session is not waiting on an approval or question.",
        bot.id,
      );
    }
    const title = `"${shell.title}"`;
    const respond = (fields: {
      readonly decision?: ProviderApprovalDecision;
      readonly answers?: Readonly<Record<string, string | ReadonlyArray<string>>>;
    }) =>
      threads
        .dispatch({
          type: "runtime-request.respond",
          commandId: CommandId.make(`bot-answer:${bot.id}:${request.id}`),
          threadId: input.threadId,
          requestId: request.id,
          ...fields,
        })
        .pipe(
          Effect.mapError((cause) =>
            botError("The session did not take the answer. Tell the user.", bot.id, cause),
          ),
        );

    if (request.kind === "user_input") {
      if (input.answers === undefined)
        return yield* botError("This is a question: answer it with `answers`.", bot.id);
      yield* respond({ answers: input.answers });
      const logged = `Answered a question in ${title}.`;
      yield* store.logAction(bot.id, logged, "answered", input.threadId);
      return { logged };
    }
    if (request.kind === "dynamic_tool_call" || request.kind === "auth_refresh")
      return yield* botError("Only the user can answer this request.", bot.id);

    if (input.decision === undefined)
      return yield* botError("This is an approval: answer it with `decision`.", bot.id);
    const item = records.turnItems.find(
      (candidate) => candidate.type === "approval_request" && candidate.requestId === request.id,
    );
    const approval = item?.type === "approval_request" ? item : undefined;
    const decision = DECISIONS[input.decision];
    const offered = approval?.options?.map((option) => option.decision) ?? DEFAULT_DECISIONS;
    if (!offered.includes(decision))
      return yield* botError(
        `This approval does not offer that. It offers: ${BOT_APPROVAL_CHOICES.filter((choice) =>
          offered.includes(DECISIONS[choice]),
        ).join(", ")}.`,
        bot.id,
      );
    yield* respond({ decision });
    const what = `"${clip(approval?.prompt ?? approval?.title ?? request.kind)}"`;
    const logged =
      input.decision === "deny"
        ? `Denied ${what} in ${title}.`
        : input.decision === "approve_for_session"
          ? `Approved ${what} for the rest of the session ${title}.`
          : `Approved ${what} in ${title}.`;
    yield* store.logAction(bot.id, logged, "answered", input.threadId);
    return { logged };
  });

  const giveSecret = Effect.fn("BotService.giveSecret")(function* (input: {
    readonly bot: Bot;
    readonly threadId: ThreadId;
    /** The secret's name, for a card without fields. */
    readonly secret?: string | undefined;
    /** Field name to secret name, for a card with fields. */
    readonly fields?: Readonly<Record<string, string>> | undefined;
  }) {
    const { bot } = input;
    yield* Effect.annotateCurrentSpan({
      "bot.id": bot.id,
      "orchestration_v2.thread_id": input.threadId,
    });
    const shell = yield* watchedSession(bot, input.threadId);
    const records = yield* threads
      .getThreadRecords(input.threadId, ["turnItems"], {
        turnItemTypes: ["secret_request"],
        messageRoles: [],
      })
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", bot.id, cause)));
    const pending = records.turnItems.filter(
      (item): item is SecretRequestItem =>
        item.type === "secret_request" && item.secretStatus === "pending",
    );
    // The card the session shows; a stale one whose run ended is refused by the answer itself.
    const shownId: string | undefined = shell.pendingRuntimeRequest?.id;
    const card =
      pending.find((item) => item.id === shownId) ??
      pending.toSorted((left, right) => right.ordinal - left.ordinal)[0];
    if (card === undefined)
      return yield* botError("That session has no pending secret request.", bot.id);

    const stored = yield* secrets.env(bot.id);
    // Trimmed as the card's own answer is when the user types it.
    const read = (name: string) => {
      const value = stored[name];
      return value === undefined
        ? botError(`You have no secret named ${name}. \`bot_secret_names\` lists yours.`, bot.id)
        : Effect.succeed(value.trim());
    };
    const given: Array<string> = [];
    let answer: SecretRequestAnswerInput["answer"];
    if (card.fields === undefined) {
      if (input.secret === undefined || input.fields !== undefined)
        return yield* botError(
          "This request asks for one value: name the secret with `secret`.",
          bot.id,
        );
      answer = { type: "save", secret: yield* read(input.secret) };
      given.push(input.secret);
    } else {
      const values: Record<string, string> = {};
      const extra = Object.keys(input.fields ?? {}).find(
        (key) => !card.fields?.some((field) => field.name === key),
      );
      if (extra !== undefined)
        return yield* botError(`This request has no field named ${extra}.`, bot.id);
      for (const field of card.fields) {
        const name = input.fields?.[field.name];
        if (name === undefined || input.secret !== undefined)
          return yield* botError(
            `This request asks for ${card.fields.map((each) => `\`${each.name}\``).join(", ")}: map each to a secret name with \`fields\`.`,
            bot.id,
          );
        values[field.name] = yield* read(name);
        if (!given.includes(name)) given.push(name);
      }
      answer = { type: "save", values };
    }
    yield* secretRequests
      .answer({ threadId: input.threadId, turnItemId: card.id, answer })
      .pipe(Effect.mapError((error) => botError(error.message, bot.id, error)));
    const logged = `Gave ${given.join(", ")} to "${shell.title}".`;
    yield* store.logAction(bot.id, logged, "gave_secret", input.threadId);
    return { logged };
  });

  return { answerRequest, giveSecret };
}
