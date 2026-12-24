import { CommandId, type RuntimeRequestId, type ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_REPLY_CHOICE_MAX_LENGTH,
  BOT_REPLY_CHOICES_MAX,
  type Bot,
  BotError,
  type BotNotice,
  type BotRunNotice,
} from "@t3tools/contracts/bot";
import type {
  OrchestrationV2ThreadShell,
  OrchestrationV2TurnItem,
} from "@t3tools/contracts/orchestrationV2";
import type { ProviderApprovalDecision } from "@t3tools/contracts/providerPolicy";
import type { SecretRequestAnswerInput } from "@t3tools/contracts/secretRequest";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";

import type * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import type * as SecretRequests from "../secrets/SecretRequests.ts";
import type * as BotSecrets from "./BotSecrets.ts";
import type * as BotStore from "./BotStore.ts";
import { requestCardText } from "./sessionWatch.ts";

/**
 * A bot answers only sessions it watches (its machine checks, for one on a linked machine), each
 * answer is logged, and a secret goes by name from the bot's store into the card as the user's
 * typed value would; its value never reaches the model or a log.
 */

export const BOT_APPROVAL_CHOICES = ["approve", "approve_for_session", "deny"] as const;
export type BotApprovalChoice = (typeof BOT_APPROVAL_CHOICES)[number];

/** What a bot answers to a session's open approval or question. */
export interface BotRequestAnswer {
  readonly threadId: ThreadId;
  readonly requestId?: RuntimeRequestId | undefined;
  readonly decision?: BotApprovalChoice | undefined;
  readonly answers?: Readonly<Record<string, string | ReadonlyArray<string>>> | undefined;
}

/** A secret card's values: `secret` for a card without fields, else one per field name. */
export interface BotSecretValues {
  readonly threadId: ThreadId;
  readonly secret?: string | undefined;
  readonly fields?: Readonly<Record<string, string>> | undefined;
}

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

type NeedsYouNotice = Extract<BotRunNotice, { readonly _tag: "needs_you" }>;
type SecretRequestItem = Extract<OrchestrationV2TurnItem, { readonly type: "secret_request" }>;

const botError = (message: string, botId?: Bot["id"], cause?: unknown) =>
  new BotError({
    message,
    ...(botId === undefined ? {} : { botId }),
    ...(cause === undefined ? {} : { cause }),
  });

const clip = (text: string) => {
  const line = text.trim().split("\n")[0]?.trim() ?? "";
  return line.length > LOGGED_TEXT_MAX_LENGTH
    ? `${line.slice(0, LOGGED_TEXT_MAX_LENGTH - 1)}…`
    : line;
};

/** What a pending secret card asks for, by label and field names only, for the wake about it. */
export function secretCardNote(item: OrchestrationV2TurnItem): string {
  if (item.type !== "secret_request" || item.secretStatus !== "pending") return "";
  const fields =
    item.fields === undefined
      ? ""
      : ` with fields ${item.fields.map((field) => `\`${field.name}\` (${field.label})`).join(", ")}`;
  return `\n\nIt is waiting on a secret card, not a question: "${item.label}"${fields}. Secret cards never show in \`t3_pending_request\`. If the user's instructions or the goal allow it, fill it now with \`bot_give_secret\` (\`bot_secret_names\` lists yours); otherwise tell the user.`;
}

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
  return item === undefined ? "" : secretCardNote(item);
});

/** A session's open question or approval, as its card shows it. */
const pendingRequestItem = Effect.fn("BotService.pendingRequestItem")(function* (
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
  return records?.turnItems.find(
    (candidate) =>
      (candidate.type === "approval_request" || candidate.type === "user_input_request") &&
      candidate.requestId === pending.id,
  );
});

/** What a session's open question or approval asks, for the wake that tells the bot about it. */
export const pendingRequestText = (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  shell: Pick<OrchestrationV2ThreadShell, "id" | "pendingRuntimeRequest">,
) =>
  pendingRequestItem(threads, shell).pipe(
    Effect.map((item) => (item === undefined ? undefined : requestCardText(item))),
  );

const NOTICE_DETAIL_MAX_LENGTH = 2_000;

/** The parts of a "needs you" notice that let the user answer it without opening the session. */
export function requestNotice(
  item: OrchestrationV2TurnItem,
): Pick<NeedsYouNotice, "detail" | "requestId" | "choices" | "questionId" | "freeText"> {
  if (item.type !== "approval_request" && item.type !== "user_input_request") return {};
  const text = requestCardText(item)?.trim() ?? "";
  const detail = text === "" ? {} : { detail: text.slice(0, NOTICE_DETAIL_MAX_LENGTH) };
  const decisions =
    item.type === "approval_request"
      ? (item.options?.map((option) => option.decision) ?? DEFAULT_DECISIONS)
      : null;
  // Only what the user can read whole and answer with yes or no is answered from the notice.
  if (
    text.length > NOTICE_DETAIL_MAX_LENGTH ||
    (decisions !== null && !(decisions.includes("accept") && decisions.includes("decline")))
  )
    return detail;
  const asked = { requestId: item.requestId, ...detail };
  if (item.type !== "user_input_request") return asked;
  const [question, ...others] = item.questions;
  if (question === undefined || others.length > 0 || question.multiSelect === true) return asked;
  const pickable =
    question.options.length > 0 &&
    question.options.length <= BOT_REPLY_CHOICES_MAX &&
    // A notice answers with the label, which the provider must take as the option's value.
    question.options.every(
      ({ label, value = label }) => value === label && label.length <= BOT_REPLY_CHOICE_MAX_LENGTH,
    );
  const freeText = question.allowCustomAnswer !== false;
  if (!pickable && !freeText) return asked;
  return {
    ...asked,
    questionId: question.id,
    ...(pickable ? { choices: question.options.map((option) => option.label) } : {}),
    ...(freeText ? { freeText } : {}),
  };
}

/** Fills a "needs you" notice about a session here from its open request. */
export const withPendingRequest = Effect.fn("BotService.withPendingRequest")(function* (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  notice: NeedsYouNotice,
) {
  const shell = yield* threads
    .getThreadShell(notice.threadId)
    .pipe(Effect.orElseSucceed(() => null));
  const item = shell === null ? undefined : yield* pendingRequestItem(threads, shell);
  return item === undefined ? notice : { ...notice, ...requestNotice(item) };
});

/** What a bot's own chat waits on, as a notice says it of a session the bot watches. */
export const askingNotice = Effect.fn("BotService.askingNotice")(function* (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  bot: Pick<Bot, "name">,
  shell: Pick<OrchestrationV2ThreadShell, "id" | "pendingRuntimeRequest">,
) {
  const pending = shell.pendingRuntimeRequest;
  const item = yield* pendingRequestItem(threads, shell);
  if (pending === null || item === undefined) return undefined;
  return {
    at: DateTime.formatIso(pending.createdAt),
    notice: {
      _tag: "needs_you",
      threadId: shell.id,
      title: bot.name,
      request: item.type === "user_input_request" ? "question" : "approval",
      ...requestNotice(item),
    },
  } satisfies BotNotice;
});

export function makeBotRequests(services: {
  readonly store: BotStore.BotStore["Service"];
  readonly threads: ThreadManagementService.ThreadManagementService["Service"];
  readonly secrets: BotSecrets.BotSecrets["Service"];
  readonly secretRequests: SecretRequests.SecretRequests["Service"];
}) {
  const { store, threads, secrets, secretRequests } = services;

  const sessionShell = Effect.fn("BotService.sessionShell")(function* (
    threadId: ThreadId,
    botId: Bot["id"] | undefined,
  ) {
    const shell = yield* threads
      .getThreadShell(threadId)
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", botId, cause)));
    if (shell === null || shell.deletedAt !== null)
      return yield* botError("That session is gone.", botId);
    return shell;
  });

  const watchedSession = Effect.fn("BotService.watchedSession")(function* (
    bot: Bot,
    threadId: ThreadId,
  ) {
    const session = yield* store.getSession(bot.id, threadId);
    if (session === null || !session.watching || session.environmentId !== undefined)
      return yield* botError(
        "You can only answer in a session you watch. Tell the user what it needs instead.",
        bot.id,
      );
    yield* store.touchWatch(bot.id, threadId);
    return yield* sessionShell(threadId, bot.id);
  });

  /**
   * Answers a session's open approval or question here, for a bot here (`botId`) or on a linked
   * machine. Returns the line its bot logs.
   */
  const answerInSession = Effect.fn("BotService.answerInSession")(function* (
    input: BotRequestAnswer & { readonly botId?: Bot["id"] | undefined },
  ) {
    const { botId } = input;
    const shell = yield* sessionShell(input.threadId, botId);
    const records = yield* threads
      .getThreadRecords(input.threadId, ["runtimeRequests", "turnItems"], {
        turnItemTypes: ["approval_request", "user_input_request", "secret_request"],
        messageRoles: [],
      })
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", botId, cause)));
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
        botId,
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
          commandId: CommandId.make(`bot-answer:${botId ?? "linked"}:${request.id}`),
          threadId: input.threadId,
          requestId: request.id,
          ...fields,
        })
        .pipe(
          Effect.mapError((cause) =>
            botError("The session did not take the answer. Tell the user.", botId, cause),
          ),
        );

    if (request.kind === "user_input") {
      if (input.answers === undefined)
        return yield* botError("This is a question: answer it with `answers`.", botId);
      yield* respond({ answers: input.answers });
      return `Answered a question in ${title}.`;
    }
    if (request.kind === "dynamic_tool_call" || request.kind === "auth_refresh")
      return yield* botError("Only the user can answer this request.", botId);

    if (input.decision === undefined)
      return yield* botError("This is an approval: answer it with `decision`.", botId);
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
        botId,
      );
    yield* respond({ decision });
    const what = `"${clip(approval?.prompt ?? approval?.title ?? request.kind)}"`;
    return input.decision === "deny"
      ? `Denied ${what} in ${title}.`
      : input.decision === "approve_for_session"
        ? `Approved ${what} for the rest of the session ${title}.`
        : `Approved ${what} in ${title}.`;
  });

  /**
   * Fills a session's pending secret card here with values already read from a bot's store, for
   * a bot here (`botId`) or on a linked machine. Returns the session's title.
   */
  const fillSecretCard = Effect.fn("BotService.fillSecretCard")(function* (
    input: BotSecretValues & { readonly botId?: Bot["id"] | undefined },
  ) {
    const { botId } = input;
    const shell = yield* sessionShell(input.threadId, botId);
    const records = yield* threads
      .getThreadRecords(input.threadId, ["turnItems"], {
        turnItemTypes: ["secret_request"],
        messageRoles: [],
      })
      .pipe(Effect.mapError((cause) => botError("Could not read that session.", botId, cause)));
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
      return yield* botError("That session has no pending secret request.", botId);

    let answer: SecretRequestAnswerInput["answer"];
    if (card.fields === undefined) {
      if (input.secret === undefined || input.fields !== undefined)
        return yield* botError(
          "This request asks for one value: name the secret with `secret`.",
          botId,
        );
      answer = { type: "save", secret: input.secret };
    } else {
      const extra = Object.keys(input.fields ?? {}).find(
        (key) => !card.fields?.some((field) => field.name === key),
      );
      if (extra !== undefined)
        return yield* botError(`This request has no field named ${extra}.`, botId);
      const values: Record<string, string> = {};
      for (const field of card.fields) {
        const value = input.fields?.[field.name];
        if (value === undefined || input.secret !== undefined)
          return yield* botError(
            `This request asks for ${card.fields.map((each) => `\`${each.name}\``).join(", ")}: map each to a secret name with \`fields\`.`,
            botId,
          );
        values[field.name] = value;
      }
      answer = { type: "save", values };
    }
    yield* secretRequests
      .answer({ threadId: input.threadId, turnItemId: card.id, answer })
      .pipe(Effect.mapError((error) => botError(error.message, botId, error)));
    return shell.title;
  });

  /**
   * The bot's secrets that `input` names, as the values a card takes, and the names given.
   * Trimmed as the card's own answer is when the user types it.
   */
  const readSecrets = Effect.fn("BotService.readSecrets")(function* (
    bot: Bot,
    input: BotSecretValues,
  ) {
    const stored = yield* secrets.env(bot.id);
    const read = (name: string) => {
      const value = stored[name];
      return value === undefined
        ? botError(`You have no secret named ${name}. \`bot_secret_names\` lists yours.`, bot.id)
        : Effect.succeed(value.trim());
    };
    const given = new Set<string>();
    let secret: string | undefined;
    if (input.secret !== undefined) {
      secret = yield* read(input.secret);
      given.add(input.secret);
    }
    let fields: Record<string, string> | undefined;
    if (input.fields !== undefined) {
      fields = {};
      for (const [field, name] of Object.entries(input.fields)) {
        fields[field] = yield* read(name);
        given.add(name);
      }
    }
    return {
      values: {
        threadId: input.threadId,
        ...(secret === undefined ? {} : { secret }),
        ...(fields === undefined ? {} : { fields }),
      } satisfies BotSecretValues,
      given: [...given],
    };
  });

  const answerRequest = Effect.fn("BotService.answerRequest")(function* (
    input: BotRequestAnswer & { readonly bot: Bot },
  ) {
    const { bot, ...answer } = input;
    yield* Effect.annotateCurrentSpan({
      "bot.id": bot.id,
      "orchestration_v2.thread_id": input.threadId,
    });
    yield* watchedSession(bot, input.threadId);
    const logged = yield* answerInSession({ ...answer, botId: bot.id });
    yield* store.logAction(bot.id, logged);
    return { logged };
  });

  const giveSecret = Effect.fn("BotService.giveSecret")(function* (
    input: BotSecretValues & { readonly bot: Bot },
  ) {
    const { bot } = input;
    yield* Effect.annotateCurrentSpan({
      "bot.id": bot.id,
      "orchestration_v2.thread_id": input.threadId,
    });
    yield* watchedSession(bot, input.threadId);
    const { values, given } = yield* readSecrets(bot, input);
    const title = yield* fillSecretCard({ ...values, botId: bot.id });
    const logged = `Gave ${given.join(", ")} to "${title}".`;
    yield* store.logAction(bot.id, logged);
    return { logged };
  });

  return { answerRequest, giveSecret, answerInSession, fillSecretCard, readSecrets };
}
