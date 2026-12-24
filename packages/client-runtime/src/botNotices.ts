import { BotId, RunId, RuntimeRequestId, type EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotOkCard, BotRunFailure, BotRunNotice } from "@t3tools/contracts/bot";
import { ScopedThreadRef } from "@t3tools/contracts/environment";
import {
  type BotNotification,
  type BotRunOutcomes,
  botNotificationReason,
  botReplyNotifies,
  botRunOutcomes,
  newBotNotification,
} from "@t3tools/shared/botNotifications";
import {
  type BotFailureWords,
  botNotificationText,
  botWaitingText,
} from "@t3tools/shared/botNotificationsCopy";
import * as Schema from "effect/Schema";
import { mSource, msg, type M } from "gt-i18n";

import type { ThreadRunSummary } from "./state/models.ts";
import { approvalTextParts } from "./state/threadRequests.ts";
import { effectiveSnoozed, type ThreadSnoozeShell } from "./state/threadSettled.ts";
import {
  resolveThreadListStatus,
  resolveThreadRequest,
  type ThreadListStatusInput,
} from "./state/threadStatus.ts";

/** What the user can answer from a card or a notification. Android keeps it as JSON meanwhile. */
export const BotAsk = Schema.Union([
  Schema.Struct({
    kind: Schema.Literal("card"),
    ref: ScopedThreadRef,
    botId: BotId,
    cardId: Schema.String,
  }),
  Schema.Struct({
    kind: Schema.Literal("approval"),
    ref: ScopedThreadRef,
    requestId: RuntimeRequestId,
  }),
  Schema.Struct({
    kind: Schema.Literal("question"),
    ref: ScopedThreadRef,
    requestId: RuntimeRequestId,
    questionId: Schema.String,
    choices: Schema.Array(Schema.String),
    /** It takes the user's own words too. */
    freeText: Schema.optional(Schema.Boolean),
  }),
  Schema.Struct({
    kind: Schema.Literal("retry"),
    ref: ScopedThreadRef,
    botId: BotId,
    runId: RunId,
  }),
]);
export type BotAsk = typeof BotAsk.Type;

export const BotAskAnswer = Schema.Union([
  Schema.Struct({ approve: Schema.Boolean }),
  Schema.Struct({ choice: Schema.String }),
  Schema.Struct({ retry: Schema.Literal(true) }),
]);
export type BotAskAnswer = typeof BotAskAnswer.Type;

/** An answer given on an Android notification, which native code keeps until it was sent. */
export const BotPendingAnswer = Schema.Struct({
  id: Schema.String,
  ask: BotAsk,
  answer: BotAskAnswer,
  /** With typed words: the bot's chat, where they go when the question does not take them. */
  chat: Schema.optional(ScopedThreadRef),
});

type NeedsYouNotice = Omit<Extract<BotRunNotice, { readonly _tag: "needs_you" }>, "_tag">;
type NoticeBot = Pick<
  Bot,
  "id" | "threadId" | "recentRuns" | "muted" | "quietHours" | "notice" | "asking" | "pendingOks"
>;

/** What this client may do for a bot, by the user's permission and the server's version. */
export interface BotAskPermissions {
  readonly answer: boolean;
  readonly retry: boolean;
}

// Approve shows only next to the whole command, and a notification has room for this much.
const APPROVAL_MAX_LENGTH = 300;
const APPROVAL_MAX_LINES = 6;

/** The command with characters a screen would not draw named, as an approval card shows it. */
const commandText = (detail: string) =>
  approvalTextParts(detail)
    .parts.map((part) => part.text)
    .join("");

const fitsNotification = (command: string) =>
  command.length <= APPROVAL_MAX_LENGTH && command.split("\n").length <= APPROVAL_MAX_LINES;

const askedDetail = (notice: NeedsYouNotice): string | null => {
  const detail = notice.detail?.trim() ?? "";
  if (detail === "") return null;
  return notice.request === "approval" ? commandText(detail) : detail;
};

const askedIn = (environmentId: EnvironmentId, notice: NeedsYouNotice): ScopedThreadRef => ({
  environmentId: notice.environmentId ?? environmentId,
  threadId: notice.threadId,
});

/** Null when only opening it can answer it, or an older server does not say enough. */
function needsYouAsk(
  environmentId: EnvironmentId,
  bot: Pick<Bot, "id">,
  notice: NeedsYouNotice,
): BotAsk | null {
  const ref = askedIn(environmentId, notice);
  if (notice.request === "card") {
    return notice.cardId === undefined
      ? null
      : { kind: "card", ref, botId: bot.id, cardId: notice.cardId };
  }
  const { requestId, questionId, choices = [], freeText = false } = notice;
  if (requestId === undefined) return null;
  if (notice.request === "approval") {
    const command = askedDetail(notice);
    return command !== null && fitsNotification(command)
      ? { kind: "approval", ref, requestId }
      : null;
  }
  return questionId === undefined || (choices.length === 0 && !freeText)
    ? null
    : { kind: "question", ref, requestId, questionId, choices, freeText };
}

/** The approval or question its own chat waits on. Null from a server that does not say. */
export function botChatRequest(
  environmentId: EnvironmentId,
  bot: Pick<Bot, "id" | "asking">,
): Pick<BotAnnouncement, "detail" | "ask"> | null {
  const notice = bot.asking?.notice;
  return notice?._tag === "needs_you"
    ? { detail: askedDetail(notice), ask: needsYouAsk(environmentId, bot, notice) }
    : null;
}

const runAgain = (
  ref: ScopedThreadRef,
  bot: Pick<Bot, "id">,
  runId: RunId | null,
  failure: BotRunFailure | undefined,
): BotAsk | null =>
  runId === null || failure?.retryable !== true
    ? null
    : { kind: "retry", ref, botId: bot.id, runId };

/** Undefined until the bot's cards load, and for a card they do not list yet. */
export type BotCardStatusOf = (
  ask: Extract<BotAsk, { readonly kind: "card" }>,
) => BotOkCard["status"] | undefined;

/**
 * Whether what it asked there still waits. Null for a session this client does not have, so
 * nothing here will tell when it was answered.
 */
export function botStillAsks(
  bot: Pick<Bot, "threadId" | "pendingOks">,
  ref: ScopedThreadRef,
  request: NeedsYouNotice["request"] | null,
  ask: BotAsk | null,
  shellOf: (ref: ScopedThreadRef) => ThreadListStatusInput | null,
  cardStatusOf: BotCardStatusOf,
): boolean | null {
  const cardsWait = (bot.pendingOks ?? 0) > 0;
  if (ask?.kind === "card") return cardsWait && (cardStatusOf(ask) ?? "pending") === "pending";
  const ownChat = ref.threadId === bot.threadId;
  // An older server does not name the card it asks with.
  if (request === "card" && ownChat && cardsWait) return true;
  const shell = shellOf(ref);
  if (shell === null) return ownChat ? false : null;
  return resolveThreadRequest(shell) !== null;
}

/** Something the user can act on without opening the bot, for a notification that is about it. */
export interface BotOpenAsk {
  readonly ask: BotAsk;
  /** ISO. */
  readonly at: string;
  readonly notification: BotNotification;
  readonly detail: string | null;
  /** The approval or question its own chat waits on, not a session it watches. */
  readonly ownRequest: boolean;
}

/**
 * What a bot's notifications can offer now: the newest request in each thread that still waits,
 * and the run that failed last.
 */
export function botOpenAsks(
  environmentId: EnvironmentId,
  bot: NoticeBot,
  shellOf: (ref: ScopedThreadRef) =>
    | (ThreadListStatusInput & {
        readonly latestRun: Pick<ThreadRunSummary, "runId" | "requestedAt"> | null;
      })
    | null,
  cardStatusOf: BotCardStatusOf,
  permissions: BotAskPermissions,
): ReadonlyArray<BotOpenAsk> {
  const asks: BotOpenAsk[] = [];
  const notices = [bot.asking, bot.notice, ...bot.recentRuns].flatMap((news) =>
    news?.notice?._tag === "needs_you"
      ? [{ at: news.at, notice: news.notice, ownRequest: news === bot.asking }]
      : [],
  );
  for (const { at, notice, ownRequest } of permissions.answer
    ? notices.sort((left, right) => Date.parse(right.at) - Date.parse(left.at))
    : []) {
    const ask = needsYouAsk(environmentId, bot, notice);
    if (ask === null) continue;
    // Its own chat can wait on a card and a question at once.
    const isCard = ask.kind === "card";
    if (
      asks.some(
        (other) => sameThread(other.ask.ref, ask.ref) && (other.ask.kind === "card") === isCard,
      )
    )
      continue;
    if (botStillAsks(bot, ask.ref, notice.request, ask, shellOf, cardStatusOf) === false) continue;
    const { _tag, ...asked } = notice;
    asks.push({
      ask,
      at,
      notification: { kind: _tag, ...asked },
      detail: askedDetail(notice),
      ownRequest,
    });
  }
  const latest = bot.recentRuns[0];
  const ref = { environmentId, threadId: bot.threadId };
  const run = shellOf(ref)?.latestRun;
  if (
    permissions.retry &&
    latest?.outcome === "failed" &&
    latest.failure !== undefined &&
    // The user may have written since, and that run failing is not this one. A missed routine
    // never ran, so its entry names no run of the thread.
    (latest.failure.reason === "missed"
      ? run === null || Date.parse(run?.requestedAt ?? "") <= Date.parse(latest.at)
      : run?.runId === latest.runId)
  ) {
    const ask = runAgain(ref, bot, latest.runId, latest.failure);
    if (ask !== null) {
      asks.push({
        ask,
        at: latest.at,
        notification: { kind: "stopped", reason: "failed", title: null, failure: latest.failure },
        detail: failureDetail(latest.failure),
        ownRequest: false,
      });
    }
  }
  return asks;
}

const sameThread = (left: ScopedThreadRef, right: ScopedThreadRef) =>
  left.threadId === right.threadId && left.environmentId === right.environmentId;

const failureDetail = (failure: BotRunFailure | undefined): string | null =>
  failure?.reason === "provider" && failure.message.trim() !== "" ? failure.message.trim() : null;

/** The buttons for an ask, the one that goes ahead first, each with what it answers. */
export function botAskActions(
  ask: BotAsk,
  resolve: M = mSource,
): ReadonlyArray<{ readonly label: string; readonly answer: BotAskAnswer }> {
  switch (ask.kind) {
    case "card":
      return [
        { label: resolve(msg("Do it")), answer: { approve: true } },
        { label: resolve(msg("Not now")), answer: { approve: false } },
      ];
    case "approval":
      return [
        { label: resolve(msg("Approve")), answer: { approve: true } },
        { label: resolve(msg("Deny")), answer: { approve: false } },
      ];
    case "question":
      return ask.choices.map((choice) => ({ label: choice, answer: { choice } }));
    case "retry":
      return [{ label: resolve(msg("Run again")), answer: { retry: true } }];
  }
}

/** Whether a typed reply gets through now: it would wait behind a question that takes only its choices. */
export const botTakesReply = (ask: BotAsk | null) =>
  ask?.kind !== "question" || ask.freeText === true;

/** An open ask as Android's notification code takes it; it hands `ask` and `answer` back as is. */
export function botAskAlert(open: BotOpenAsk, words: BotFailureWords, resolve: M = mSource) {
  const { ask, detail } = open;
  const text = open.ownRequest
    ? botWaitingText(ask.kind === "approval" ? "approval" : "question", resolve)
    : (botNotificationText(open.notification, resolve, words) ?? "");
  return {
    id: ask.kind === "card" ? ask.cardId : ask.kind === "retry" ? ask.runId : ask.requestId,
    path: `/threads/${encodeURIComponent(ask.ref.environmentId)}/${encodeURIComponent(ask.ref.threadId)}`,
    kind: ask.kind,
    at: Date.parse(open.at),
    // The alert as a server sends it, by which native code knows which request it is about.
    alert: botNotificationReason(open.notification),
    text:
      detail === null
        ? text
        : // Folded, a notification shows one line, and the bot's name already stands over it.
          open.ownRequest && ask.kind === "question"
          ? detail
          : `${text}\n${detail}`,
    ask,
    actions: botAskActions(ask, resolve),
  };
}

/** What one bot looked like last time, so only a change announces. */
export interface BotNoticeMemory {
  readonly outcomes: BotRunOutcomes;
  /** Its chat's shell had loaded, so a state seen now is news rather than a first look. */
  readonly shellSeen: boolean;
  readonly attention: string | null;
  readonly runId: RunId | null;
  readonly runCompleted: boolean;
}

/** The parts of a bot chat's shell that decide what it announces. */
export type BotNoticeShell = ThreadListStatusInput &
  ThreadSnoozeShell & {
    readonly archivedAt: string | null;
    readonly latestRun: Pick<
      ThreadRunSummary,
      "runId" | "status" | "requestedAt" | "completedAt"
    > | null;
  };

export interface BotAnnouncement {
  /** What it waits on or reports; null shows what it last said. */
  readonly notice: string | null;
  /** The command, the question, the card's detail, or what the provider said when a run failed. */
  readonly detail: string | null;
  /** What the card's own buttons answer, whether the user may or not; null leaves Open. */
  readonly ask: BotAsk | null;
  readonly needsYou: boolean;
  /** What it needs the user for; null for news. */
  readonly request: NeedsYouNotice["request"] | null;
  /** Where the user is asked; the card stays until it no longer waits there. Null for news. */
  readonly askedIn: ScopedThreadRef | null;
  /** Where Open leads: its chat, or a session it watches that waits on the user. */
  readonly openThreadId: Bot["threadId"];
  /** Its chat and any session the news is about; with one of them open, the card stays away. */
  readonly threads: ReadonlyArray<ScopedThreadRef>;
}

/**
 * What a bot has to say since `previous`, as the web app's notifications decide it: a request in
 * its own chat, then an unattended run's outcome, then its reply to the user. First sight of a
 * bot or of its chat announces nothing, so opening the app does not replay old news.
 */
export function observeBotForNotice(
  previous: BotNoticeMemory | undefined,
  environmentId: EnvironmentId,
  bot: NoticeBot,
  shell: BotNoticeShell | null,
  options: {
    /** ISO. */
    readonly now: string;
    readonly failureWords?: (failure: BotRunFailure) => BotFailureWords;
    /** English when absent. */
    readonly resolve?: M;
  },
): { readonly memory: BotNoticeMemory; readonly announcement: BotAnnouncement | null } {
  const { now, resolve } = options;
  const status = shell === null ? null : resolveThreadListStatus(shell);
  const request = status === "approval" ? "approval" : status === "input" ? "question" : null;
  const run = shell?.latestRun ?? null;
  const memory: BotNoticeMemory = {
    outcomes: botRunOutcomes(bot),
    shellSeen: shell !== null,
    attention:
      request === null ? null : `${status}:${shell?.pendingUserInputAt ?? run?.runId ?? ""}`,
    runId: run?.runId ?? null,
    runCompleted: run?.status === "completed",
  };
  const archived = shell !== null && shell.archivedAt !== null;
  if (previous === undefined || archived) return { memory, announcement: null };
  const chat = { environmentId, threadId: bot.threadId };
  const seenBefore = previous.shellSeen;

  if (seenBefore && request !== null && memory.attention !== previous.attention) {
    return {
      memory,
      announcement: {
        notice: botWaitingText(request, resolve),
        // Its server says what it asks apart from the shell, so `botChatRequest` fills these in.
        detail: null,
        ask: null,
        needsYou: true,
        request,
        askedIn: chat,
        openThreadId: bot.threadId,
        threads: [chat],
      },
    };
  }
  const snoozed = shell !== null && effectiveSnoozed(shell, { now });
  const found = newBotNotification(previous.outcomes, bot);
  if (found !== null && (found.notification.kind === "needs_you" || !snoozed)) {
    const { notification, runId } = found;
    const asks = notification.kind === "needs_you";
    const failure = notification.kind === "stopped" ? notification.failure : undefined;
    return {
      memory,
      announcement: {
        notice: botNotificationText(
          notification,
          resolve,
          failure === undefined ? undefined : options.failureWords?.(failure),
        ),
        detail: asks ? askedDetail(notification) : failureDetail(failure),
        ask: asks
          ? needsYouAsk(environmentId, bot, notification)
          : runAgain(chat, bot, runId, failure),
        needsYou: asks,
        request: asks ? notification.request : null,
        askedIn: asks ? askedIn(environmentId, notification) : null,
        // A session on another machine opens only from its bot's chat.
        openThreadId:
          asks && notification.environmentId === undefined ? notification.threadId : bot.threadId,
        threads:
          notification.kind === "needs_you"
            ? [chat, askedIn(environmentId, notification)]
            : "threadId" in notification
              ? [chat, { environmentId, threadId: notification.threadId }]
              : [chat],
      },
    };
  }
  // A run the user asked for that just finished: the reply itself is the news.
  if (
    seenBefore &&
    run !== null &&
    memory.runCompleted &&
    !(previous.runId === run.runId && previous.runCompleted) &&
    botReplyNotifies(bot, {
      runId: run.runId,
      completedAtMs: run.completedAt === null ? null : Date.parse(run.completedAt),
    }) &&
    !snoozed
  ) {
    return {
      memory,
      announcement: {
        notice: null,
        detail: null,
        ask: null,
        needsYou: false,
        request: null,
        askedIn: null,
        openThreadId: bot.threadId,
        threads: [chat],
      },
    };
  }
  return { memory, announcement: null };
}
