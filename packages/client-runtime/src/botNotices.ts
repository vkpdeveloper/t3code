import { BotId, RunId, RuntimeRequestId, type EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotRunFailure, BotRunNotice } from "@t3tools/contracts/bot";
import { ScopedThreadRef } from "@t3tools/contracts/environment";
import {
  type BotNotification,
  type BotRunOutcomes,
  botNotificationReason,
  botNotificationThreadIds,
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
});

type NeedsYouNotice = Omit<Extract<BotRunNotice, { readonly _tag: "needs_you" }>, "_tag">;
type NoticeBot = Pick<
  Bot,
  "id" | "threadId" | "recentRuns" | "muted" | "quietHours" | "notice" | "pendingOks"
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
  const { requestId, questionId, choices = [] } = notice;
  if (requestId === undefined) return null;
  if (notice.request === "approval") {
    const command = askedDetail(notice);
    return command !== null && fitsNotification(command)
      ? { kind: "approval", ref, requestId }
      : null;
  }
  return questionId === undefined || choices.length === 0
    ? null
    : { kind: "question", ref, requestId, questionId, choices };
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

/** Whether what it asked there still waits. A session this client does not have counts as waiting. */
export function botStillAsks(
  bot: Pick<Bot, "threadId" | "pendingOks">,
  ref: ScopedThreadRef,
  shell: ThreadListStatusInput | null,
): boolean {
  const ownChat = ref.threadId === bot.threadId;
  if (ownChat && (bot.pendingOks ?? 0) > 0) return true;
  return shell === null ? !ownChat : resolveThreadRequest(shell) !== null;
}

/** Something the user can act on without opening the bot, for a notification that is about it. */
export interface BotOpenAsk {
  readonly ask: BotAsk;
  /** ISO. */
  readonly at: string;
  readonly notification: BotNotification;
  readonly detail: string | null;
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
  permissions: BotAskPermissions,
): ReadonlyArray<BotOpenAsk> {
  const asks: BotOpenAsk[] = [];
  const notices = [bot.notice, ...bot.recentRuns].flatMap((news) =>
    news?.notice?._tag === "needs_you" ? [{ at: news.at, notice: news.notice }] : [],
  );
  for (const { at, notice } of permissions.answer
    ? notices.sort((left, right) => Date.parse(right.at) - Date.parse(left.at))
    : []) {
    const ask = needsYouAsk(environmentId, bot, notice);
    if (ask === null || asks.some((other) => sameThread(other.ask.ref, ask.ref))) continue;
    if (!botStillAsks(bot, ask.ref, shellOf(ask.ref))) continue;
    const { _tag, ...asked } = notice;
    asks.push({
      ask,
      at,
      notification: { kind: _tag, ...asked },
      detail: askedDetail(notice),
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

/** An open ask as Android's notification code takes it; it hands `ask` and `answer` back as is. */
export function botAskAlert(open: BotOpenAsk, words: BotFailureWords, resolve: M = mSource) {
  const { ask, detail } = open;
  const text = botNotificationText(open.notification, resolve, words) ?? "";
  return {
    id: ask.kind === "card" ? ask.cardId : ask.kind === "retry" ? ask.runId : ask.requestId,
    path: `/threads/${encodeURIComponent(ask.ref.environmentId)}/${encodeURIComponent(ask.ref.threadId)}`,
    kind: ask.kind,
    at: Date.parse(open.at),
    // The alert as a server sends it, by which native code knows which request it is about.
    alert: botNotificationReason(open.notification),
    text: detail === null ? text : `${text}\n${detail}`,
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
  /** What the card's own buttons answer; null leaves Open. */
  readonly ask: BotAsk | null;
  readonly needsYou: boolean;
  /** Where the user is asked; the card stays until it no longer waits there. Null for news. */
  readonly askedIn: ScopedThreadRef | null;
  /** Where Open leads: its chat, or a session it watches that waits on the user. */
  readonly openThreadId: Bot["threadId"];
  /** Its chat and any session the news is about; with one of them open, the card stays away. */
  readonly threadIds: ReadonlyArray<Bot["threadId"]>;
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
    readonly permissions: BotAskPermissions;
    readonly failureWords?: (failure: BotRunFailure) => BotFailureWords;
    /** English when absent. */
    readonly resolve?: M;
  },
): { readonly memory: BotNoticeMemory; readonly announcement: BotAnnouncement | null } {
  const { now, permissions, resolve } = options;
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
        detail: null,
        ask: null,
        needsYou: true,
        askedIn: chat,
        openThreadId: bot.threadId,
        threadIds: [bot.threadId],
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
          ? permissions.answer
            ? needsYouAsk(environmentId, bot, notification)
            : null
          : permissions.retry
            ? runAgain(chat, bot, runId, failure)
            : null,
        needsYou: asks,
        askedIn: asks ? askedIn(environmentId, notification) : null,
        // A session on another machine opens only from its bot's chat.
        openThreadId:
          asks && notification.environmentId === undefined ? notification.threadId : bot.threadId,
        threadIds: botNotificationThreadIds(bot.threadId, notification),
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
        askedIn: null,
        openThreadId: bot.threadId,
        threadIds: [bot.threadId],
      },
    };
  }
  return { memory, announcement: null };
}
