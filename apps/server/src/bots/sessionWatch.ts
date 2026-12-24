import type { MessageId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_WATCH_DAILY_FOLLOW_UP_LIMIT,
  type BotRunNotice,
  type BotSession,
} from "@t3tools/contracts/bot";
import {
  type OrchestrationV2ConversationMessage,
  type OrchestrationV2DomainEvent,
  type OrchestrationV2ThreadShell,
  type OrchestrationV2TurnItem,
  RUN_STOPPED_BY_USER_REASON,
} from "@t3tools/contracts/orchestrationV2";
import type {
  OrchestratorMcpThreadDetail,
  OrchestratorMcpThreadRun,
  OrchestratorMcpThreadTimelineItem,
} from "@t3tools/contracts/orchestratorMcp";
import { sentMessageFromToolItem } from "@t3tools/shared/toolOutput";
import * as DateTime from "effect/DateTime";

export type BotSessionWakeKind =
  | "finished"
  | "failed"
  | "stopped"
  | "needs-input"
  | "set-aside"
  | "user-message"
  | "sent-to-user";

export interface BotSessionWake {
  readonly kind: BotSessionWakeKind;
  /** Names the transition, so one finished run or one open request wakes the bot once. */
  readonly key: string;
  /** The run status, the request kind, or how the user set it aside. */
  readonly detail: string;
  /** Its last reply, what it asks, what it sent the user, or what the user wrote. */
  readonly excerpt?: string;
}

/** A watched session as a wake names it; `machine` and `environmentId` for one on a linked machine. */
export interface WakeSession {
  readonly threadId: string;
  readonly title: string;
  readonly machine?: string | undefined;
  readonly environmentId?: string | undefined;
}

const EXCERPT_MAX_LENGTH = 400;
// Nine in ten sessions' last replies fit, so the bot can act on one without reading the session.
const REPLY_MAX_LENGTH = 3_000;
const RECENT_WAKE_KEYS = 16;

const excerpt = (text: string) => {
  const flat = text.trim().replaceAll(/\s+/g, " ");
  return flat.length > EXCERPT_MAX_LENGTH ? `${flat.slice(0, EXCERPT_MAX_LENGTH - 1)}…` : flat;
};

/** A session's last reply as a wake carries it: whole, or its start with a note that it is cut. */
export const replyExcerpt = (text: string) => {
  const reply = text.trim();
  return reply.length > REPLY_MAX_LENGTH
    ? `${reply.slice(0, REPLY_MAX_LENGTH)}…\n(Cut here; the rest is in the session.)`
    : reply;
};

/** A run's end, which waits a moment to wake the bot together with others. */
export const isRunEnd = (wake: BotSessionWake) =>
  wake.kind === "finished" || wake.kind === "failed" || wake.kind === "stopped";

/** Wakes that ask the bot to look at the work; the rest are notes it usually stays quiet on. */
export const isActionableWake = (wake: BotSessionWake) =>
  isRunEnd(wake) || wake.kind === "needs-input";

/**
 * What a watched thread asks of the bot now, or null while it works or rests. `stoppedBy` is who
 * asked to stop its last run, when known: a stop an agent asked for (the bot itself, or one
 * coordinating the session) wakes nobody.
 */
export function botSessionWake(
  shell: Pick<
    OrchestrationV2ThreadShell,
    "status" | "activeRunId" | "latestRunId" | "pendingRuntimeRequest"
  >,
  stoppedBy?: "user" | "agent",
): (BotSessionWake & { readonly kind: "needs-input" | "finished" | "failed" | "stopped" }) | null {
  const request = shell.pendingRuntimeRequest;
  // Includes a question the run keeps working past: its answer is wanted while it runs.
  if (request !== null) {
    // A user-only request is a card such as a secret, not a provider question or approval.
    const detail = request.userOnly === true ? "user_only" : request.kind;
    return { kind: "needs-input", key: `request:${request.id}`, detail };
  }
  if (shell.activeRunId !== null || shell.latestRunId === null) return null;
  const ended = { key: `run:${shell.latestRunId}`, detail: shell.status };
  switch (shell.status) {
    case "completed":
      return { kind: "finished", ...ended };
    case "interrupted":
      if (stoppedBy === "agent") return null;
      return { kind: stoppedBy === "user" ? "stopped" : "failed", ...ended };
    case "failed":
    case "cancelled":
      return { kind: "failed", ...ended };
    default:
      return null;
  }
}

type AsideShell = Pick<
  OrchestrationV2ThreadShell,
  "archivedAt" | "settledOverride" | "settledAt" | "snoozedUntil" | "snoozedAt"
>;

/**
 * The user archiving, snoozing or settling the session, keyed by when, so each time wakes once.
 * Only a linked machine's bot hears of it; a bot here ends or keeps its watch quietly.
 */
export function setAsideWake(shell: AsideShell): BotSessionWake | null {
  const aside = (detail: string, at: DateTime.Utc) => ({
    kind: "set-aside" as const,
    key: `aside:${detail}:${DateTime.formatIso(at)}`,
    detail,
  });
  if (shell.archivedAt !== null) return aside("archived", shell.archivedAt);
  const snoozedAt = shell.snoozedAt ?? shell.snoozedUntil;
  if (shell.snoozedUntil != null && snoozedAt != null) return aside("snoozed", snoozedAt);
  if (shell.settledOverride === "settled" && shell.settledAt !== null)
    return aside("settled", shell.settledAt);
  return null;
}

/** Why a watch ended without the user stopping it; "bot" is the bot letting go until new work. */
export type BotWatchEndReason = NonNullable<BotSession["watchEnded"]> | "bot";

/** How long a finished thread nobody engages with stays watched. */
export const WATCH_IDLE_MS = 24 * 60 * 60 * 1000;

type WatchEndShell = Pick<
  OrchestrationV2ThreadShell,
  | "deletedAt"
  | "archivedAt"
  | "settledOverride"
  | "activeRunId"
  | "pendingRuntimeRequest"
  | "createdAt"
  | "latestRunStartedAt"
  | "latestRunCompletedAt"
  | "latestUserMessageAt"
  | "lastVisitedAt"
  | "snoozedUntil"
>;

/** What ending a watch on its own looks at: when the bot last asked about it, and its goal. */
interface WatchRest {
  readonly touchedAtMs: number;
  readonly goal: string | null;
}

/**
 * Why a watch here ends without waking the bot, or null. Deleting, archiving and settling end it
 * at once. One without a goal ends after a day with no run, request, message, visit, snooze or
 * read by the bot. One with a goal is kept until it is met or the user stops it.
 */
export function watchEndReason(
  shell: WatchEndShell | null,
  watch: WatchRest,
  nowMs: number,
): BotWatchEndReason | null {
  if (shell === null || shell.deletedAt !== null) return "deleted";
  if (shell.archivedAt !== null) return "archived";
  if (shell.settledOverride === "settled") return "settled";
  if (watch.goal !== null) return null;
  if (shell.activeRunId !== null || shell.pendingRuntimeRequest !== null) return null;
  const lastActivityMs = Math.max(
    watch.touchedAtMs,
    ...[
      shell.createdAt,
      shell.latestRunStartedAt,
      shell.latestRunCompletedAt,
      shell.latestUserMessageAt,
      shell.lastVisitedAt,
      shell.snoozedUntil,
    ]
      .filter((at) => at != null)
      .map(DateTime.toEpochMillis),
  );
  return nowMs - lastActivityMs >= WATCH_IDLE_MS ? "idle" : null;
}

/**
 * The same for a session on a linked machine, read over the link. Nothing follows it once the
 * watch ends, so undoing an archive or settle there does not bring it back.
 */
export function remoteWatchEndReason(
  thread: Pick<
    OrchestratorMcpThreadDetail,
    "activeRunId" | "pendingRequestCount" | "updatedAt" | "snoozedUntil" | "archived" | "settled"
  >,
  watch: WatchRest,
  nowMs: number,
): "idle" | "archived" | "settled" | null {
  if (thread.archived) return "archived";
  if (thread.settled) return "settled";
  if (watch.goal !== null) return null;
  if (thread.activeRunId !== null || thread.pendingRequestCount > 0) return null;
  const lastActivityMs = Math.max(
    watch.touchedAtMs,
    Date.parse(thread.updatedAt),
    thread.snoozedUntil == null ? 0 : Date.parse(thread.snoozedUntil),
  );
  return nowMs - lastActivityMs >= WATCH_IDLE_MS ? "idle" : null;
}

/**
 * What a read of a session on a linked machine does to a watch the bot let go: it stops being
 * followed once the session rests or is set aside, and comes back on a transition it has not seen.
 */
export function letGoStep(
  thread: Parameters<typeof remoteWatchEndReason>[0],
  watch: { readonly touchedAtMs: number; readonly recentWakeKeys: ReadonlyArray<string> },
  wakes: ReadonlyArray<BotSessionWake>,
  nowMs: number,
): "idle" | "archived" | "settled" | "revive" | null {
  const ended = remoteWatchEndReason(thread, { ...watch, goal: null }, nowMs);
  if (ended !== null) return ended;
  return freshWakes(wakes, watch.recentWakeKeys).some(isActionableWake) ? "revive" : null;
}

/**
 * Whether a watch that ended quietly comes back: the user undoing what ended it, new work in an
 * idle thread the bot started, or any new work in one the bot let go. A deleted thread never does.
 */
export function watchRevives(
  reason: BotWatchEndReason,
  change: "unarchived" | "unsettled" | "new-work",
  startedByBot: boolean,
): boolean {
  switch (change) {
    case "unarchived":
      return reason === "archived";
    case "unsettled":
      return reason === "settled";
    case "new-work":
      return reason === "bot" || (reason === "idle" && startedByBot);
  }
}

const WATCH_END_TEXT = {
  idle: "nothing happened in it for a day",
  archived: "it was archived",
  settled: "it was settled",
  deleted: "it was deleted",
  bot: "the bot let it go until new work",
} satisfies Record<BotWatchEndReason, string>;

/** The activity line for a watch that ended quietly; `described` names the session. */
export const watchEndText = (reason: BotWatchEndReason, described: string) =>
  `Stopped watching ${described}: ${WATCH_END_TEXT[reason]}.`;

/** Who asked for a stop, from its interrupt request: a Stop without a reason is the user's. */
export const runStopper = (reason: string): "user" | "agent" =>
  reason === RUN_STOPPED_BY_USER_REASON ? "user" : "agent";

/** Written by the user, not sent by an agent, a routine, a wake or another machine. */
export const isUserWritten = (message: OrchestrationV2ConversationMessage) =>
  message.role === "user" &&
  message.createdBy === "user" &&
  !message.streaming &&
  message.senderThreadId === undefined &&
  message.linkedSender === undefined &&
  message.scheduledTaskId === undefined;

/** The user writing in a session the bot has been following up, so it knows they took over. */
export const userMessageWake = (messageId: string, text: string): BotSessionWake => ({
  kind: "user-message",
  key: `user:${messageId}`,
  detail: "",
  excerpt: excerpt(text),
});

/**
 * A message the agent sent the user mid-run apart from its answer: `send_to_user`, or a
 * provider's async delivery. Agents send one only when the user must read something before the
 * run ends, such as what a question refers to, so it wakes the bot at once; no other step does.
 * `messageText` fills in a body a deduped stream left out.
 */
export function sentToUserWake(
  item: OrchestrationV2TurnItem,
  messageText?: (id: MessageId) => string | undefined,
): BotSessionWake | null {
  let text: string | undefined;
  if (item.type === "dynamic_tool" && item.status === "completed")
    text = sentMessageFromToolItem(item);
  else if (item.type === "assistant_message" && item.delivery === "async" && !item.streaming)
    text = item.textOmitted === true ? messageText?.(item.messageId) : item.text;
  else return null;
  if (text === undefined) return null;
  return {
    kind: "sent-to-user",
    key: `said:${item.id}`,
    detail: "",
    ...(text.trim() === "" ? {} : { excerpt: excerpt(text) }),
  };
}

/** What an approval or question card asks. */
export function requestCardText(item: OrchestrationV2TurnItem): string | undefined {
  if (item.type === "approval_request") return item.prompt ?? item.title ?? undefined;
  if (item.type === "user_input_request")
    return item.questions.map((question) => question.question).join(" / ");
  return undefined;
}

/**
 * The request a live event opens in a session on a linked machine, keyed as one here is so each
 * wakes the bot once: an approval or question (`asked` gives what its card asks), or a secret card.
 */
export function openedRequestWake(
  event: OrchestrationV2DomainEvent,
  asked: (requestId: string) => string | undefined,
): BotSessionWake | null {
  if (event.type === "runtime-request.updated" && event.payload.status === "pending") {
    const text = asked(event.payload.id)?.trim();
    return {
      kind: "needs-input",
      key: `request:${event.payload.id}`,
      detail: event.payload.kind,
      ...(text === undefined || text === "" ? {} : { excerpt: excerpt(text) }),
    };
  }
  if (
    event.type === "turn-item.updated" &&
    event.payload.type === "secret_request" &&
    event.payload.secretStatus === "pending"
  )
    return { kind: "needs-input", key: `request:${event.payload.id}`, detail: "user_only" };
  return null;
}

/** Marks the bot's own follow-up in a session it watches; only a user message after one wakes it. */
export const botSentKey = (messageId: string) => `sent:${messageId}`;

/**
 * The transitions in `candidates` not yet woken for, given the keys a watch remembers. A user
 * message counts only once the bot has followed up since the last one, so a user working in the
 * session by hand does not wake the bot for every message.
 */
export function freshWakes(
  candidates: ReadonlyArray<BotSessionWake>,
  recentKeys: ReadonlyArray<string>,
): ReadonlyArray<BotSessionWake> {
  const seen = new Set(recentKeys);
  const lastSent = recentKeys.findLastIndex((key) => key.startsWith("sent:"));
  const lastUser = recentKeys.findLastIndex((key) => key.startsWith("user:"));
  const fresh: Array<BotSessionWake> = [];
  for (const wake of candidates) {
    if (seen.has(wake.key)) continue;
    seen.add(wake.key);
    if (wake.kind === "user-message" && lastSent <= lastUser) continue;
    fresh.push(wake);
  }
  return fresh;
}

/** The keys a watch keeps after a check; ones seen again move to the end so they never age out. */
export function rememberWakeKeys(
  recentKeys: ReadonlyArray<string>,
  keys: ReadonlyArray<string>,
): ReadonlyArray<string> {
  const added = new Set(keys);
  return [...recentKeys.filter((key) => !added.has(key)), ...added].slice(-RECENT_WAKE_KEYS);
}

const TERMINAL_RUN_KINDS: Partial<Record<string, BotSessionWakeKind>> = {
  completed: "finished",
  failed: "failed",
  interrupted: "failed",
  cancelled: "failed",
};

/**
 * The wakes a session on a linked machine shows when read over the link: how its last run ended,
 * once nothing runs there, and an open request. Setting it aside there wakes nobody.
 */
export function remoteSessionWakes(read: {
  readonly thread: Pick<
    OrchestratorMcpThreadDetail,
    "activeRunId" | "latestRunId" | "pendingRequestCount"
  >;
  readonly recentRuns: ReadonlyArray<
    Pick<OrchestratorMcpThreadRun, "runId" | "status" | "startedAt">
  >;
  readonly items: ReadonlyArray<Pick<OrchestratorMcpThreadTimelineItem, "type" | "text">>;
}): ReadonlyArray<BotSessionWake> {
  const { thread } = read;
  const wakes: Array<BotSessionWake> = [];
  // Newest first; a queued run removed before it started never ran.
  const run = read.recentRuns.find((candidate) => candidate.startedAt !== null);
  const kind = run === undefined ? undefined : TERMINAL_RUN_KINDS[run.status];
  if (thread.activeRunId === null && run !== undefined && kind !== undefined) {
    const reply = read.items.findLast((item) => item.type === "assistant_message")?.text?.trim();
    wakes.push({
      kind,
      key: `run:${run.runId}`,
      detail: run.status,
      ...(kind === "finished" && reply ? { excerpt: replyExcerpt(reply) } : {}),
    });
  }
  if (thread.pendingRequestCount > 0)
    wakes.push({
      kind: "needs-input",
      key: remotePendingKey(thread.activeRunId ?? thread.latestRunId),
      detail: "request",
    });
  return wakes;
}

/**
 * A read over the link counts a run's open requests, not which, so a run with any wakes once;
 * a request its live stream already woke the bot for marks this key seen.
 */
export const remotePendingKey = (runId: string | null | undefined) => `pending:${runId ?? "none"}`;

/**
 * What a wake's run means to the user if the bot speaks up: a session it may not answer for, or
 * the last follow-up of the day. Other runs are judged by what the bot does.
 */
export function sessionWakeNotice(input: {
  readonly wakes: ReadonlyArray<BotSessionWake>;
  readonly threadId: OrchestrationV2ThreadShell["id"];
  readonly title: string;
  readonly limitReached: boolean;
}): BotRunNotice | undefined {
  const { threadId, title } = input;
  if (input.limitReached) return { _tag: "follow_up_limit", threadId, title };
  const waiting = input.wakes.find((wake) => wake.kind === "needs-input");
  if (waiting === undefined) return undefined;
  const request =
    waiting.detail === "user_input"
      ? "question"
      : waiting.detail === "user_only"
        ? "card"
        : "approval";
  return { _tag: "needs_you", threadId, title, request };
}

const FOLLOW_UP_WINDOW_MS = 24 * 60 * 60 * 1000;

/** Wakes of a watch with a goal, counted in a window that opens with the first and lasts a day. */
export interface BotFollowUps {
  readonly count: number;
  readonly sinceMs: number | null;
}

export const followUpsInWindow = (followUps: BotFollowUps, nowMs: number) =>
  followUps.sinceMs !== null && nowMs - followUps.sinceMs < FOLLOW_UP_WINDOW_MS
    ? followUps.count
    : 0;

/**
 * Whether a wake for a watch with a goal goes ahead, so a loop cannot run all night: follow-ups
 * up to the daily limit, then one wake to tell the user, then none until the window ends. The
 * count goes one past the limit to mark that the user was told.
 */
export function goalWakeStep(
  followUps: BotFollowUps,
  nowMs: number,
  limit = BOT_WATCH_DAILY_FOLLOW_UP_LIMIT,
): { readonly step: "follow-up" | "limit-reached" | "skip"; readonly followUps: BotFollowUps } {
  const count = followUpsInWindow(followUps, nowMs);
  if (count > limit) return { step: "skip", followUps };
  const sinceMs = count === 0 ? nowMs : followUps.sinceMs;
  return {
    step: count < limit ? "follow-up" : "limit-reached",
    followUps: { count: count + 1, sinceMs },
  };
}

const quoted = (label: string, text: string | undefined) =>
  text === undefined ? "" : ` ${label}: "${text}"`;

/** One transition, as a clause after the session's name. */
function describeWake(wake: BotSessionWake): string {
  switch (wake.kind) {
    case "finished":
      return wake.excerpt === undefined
        ? "finished."
        : `finished. Its last reply:\n"""\n${wake.excerpt}\n"""`;
    case "failed":
      return `ended as ${wake.detail}.`;
    case "stopped":
      return "was stopped by the user.";
    case "needs-input": {
      const what =
        wake.detail === "user_input"
          ? "is waiting for an answer to a question."
          : wake.detail === "user_only"
            ? "is waiting on a card for the user, such as a secret."
            : wake.detail === "request"
              ? "is waiting for an answer or an approval."
              : "is waiting for an approval.";
      return `${what}${quoted("It asks", wake.excerpt)}`;
    }
    case "set-aside":
      return `was ${wake.detail} by the user.`;
    case "user-message":
      return `got a message from the user, who may be taking over from you.${quoted("They wrote", wake.excerpt)}`;
    case "sent-to-user":
      return `sent the user a message while it works.${quoted("It wrote", wake.excerpt)}`;
  }
}

const describeSession = (session: WakeSession) =>
  session.machine === undefined
    ? `The session "${session.title}" (thread ${session.threadId})`
    : `The session "${session.title}" on ${session.machine} (thread ${session.threadId}, environmentId ${session.environmentId ?? ""})`;

export const describeWakes = (session: WakeSession, wakes: ReadonlyArray<BotSessionWake>) => {
  const subject = describeSession(session);
  const [only] = wakes;
  if (wakes.length === 1 && only !== undefined) return `${subject} ${describeWake(only)}`;
  return `${subject}:\n${wakes.map((wake) => `- It ${describeWake(wake)}`).join("\n")}`;
};

/** What to do next, after what changed; on its own line below a quoted reply. */
export const thenNext = (what: string, next: string) =>
  `${what}${what.endsWith('"""') ? "\n" : " "}${next}`;

const QUIET = "call `bot_stay_quiet` and end the turn";

/** What to do about the quiet notes among the wakes, when nothing in them needs a look. */
const quietNext = (wakes: ReadonlyArray<BotSessionWake>) => {
  if (wakes.some((wake) => wake.kind === "user-message"))
    return `Do not follow up on top of them. Unless what they wrote changes what your instructions ask of you, ${QUIET}.`;
  if (wakes.some((wake) => wake.kind === "sent-to-user"))
    return `If it asks something your instructions let you answer, answer it with \`t3_thread_send\`; if the user should see it, tell them; otherwise ${QUIET}.`;
  return `Tell the user only if they are waiting on it; otherwise ${QUIET}.`;
};

/** What a wake says about one watched session. */
export interface SessionNews {
  readonly session: WakeSession;
  readonly wakes: ReadonlyArray<BotSessionWake>;
  readonly goal: string | null;
  readonly limitReached?: boolean;
}

const LIMIT_REACHED = `You have followed it up ${BOT_WATCH_DAILY_FOLLOW_UP_LIMIT} times today, the daily limit, so you will not be woken for it again today. Do not follow up.`;

/** The prompt a wake for watched sessions puts in the bot's thread. */
export function botSessionWakeText(news: ReadonlyArray<SessionNews>): string {
  const [only] = news;
  if (news.length === 1 && only !== undefined) return oneSessionWakeText(only);
  const goals = news.some((entry) => entry.goal !== null);
  return [
    "These sessions you watch changed:",
    ...news.map(({ session, wakes, goal, limitReached }) =>
      [
        describeWakes(session, wakes),
        ...(goal === null ? [] : [`Its goal: ${goal}`]),
        ...(limitReached === true ? [LIMIT_REACHED] : []),
      ].join("\n"),
    ),
    [
      "Take them together and write the user one message at most: each outcome in a sentence or two (not its report), and what needs them. Read one with `t3_thread_read` only if you need more than is above.",
      ...(goals
        ? [
            "For one with a goal, decide whether it is met. If not, send it one concrete follow-up with `t3_thread_send`; if it is, stop watching it with `bot_watch_thread` (`watch: false`), unless the goal says to keep watching; if it failed twice in a row or needs something only the user can give, tell them.",
          ]
        : []),
      ...(news.some((entry) => entry.wakes.some((wake) => wake.kind === "stopped"))
        ? ["Do not follow up one the user stopped."]
        : []),
      `If you already told them, or nothing here is worth their attention, ${QUIET}.`,
    ].join(" "),
  ].join("\n\n");
}

function oneSessionWakeText({ session, wakes, goal, limitReached }: SessionNews): string {
  const what = describeWakes(session, wakes);
  const remote = session.machine !== undefined;
  const tool = remote
    ? `\`t3_thread_read\` (\`environmentId\` ${session.environmentId ?? ""})`
    : "`t3_thread_read`";
  const read = `Read it with ${tool}`;
  const answer =
    "Answer it with `bot_answer_request`, or `bot_give_secret` for a secret, only if your instructions from the user allow it; otherwise tell the user what it needs.";
  const actionable = wakes.filter(isActionableWake);
  const userStepped = wakes.some((wake) => wake.kind === "stopped" || wake.kind === "user-message");
  const waiting = actionable.some((wake) => wake.kind === "needs-input");
  // With its last reply in hand the bot need not spend a step reading the session.
  const told = actionable.every((wake) => wake.kind === "finished" && wake.excerpt !== undefined);
  if (actionable.length === 0) return thenNext(what, quietNext(wakes));
  if (goal === null) {
    const next = waiting
      ? `${read}. ${answer}`
      : userStepped
        ? `The user stepped in: do not restart or follow it up unless they asked you to. Tell them only what they would want to know; otherwise ${QUIET}.`
        : `${told ? `Read more with ${tool} only if you need it. Act on it` : `${read} and act on it`} as your instructions ask: tell the user the outcome in a sentence or two (not its report), or follow up with \`t3_thread_send\`. If you already told them this outcome, or nothing in it is worth their attention, ${QUIET}.`;
    return thenNext(what, next);
  }
  const goalText = `Its goal:\n${goal}`;
  if (limitReached === true) {
    const tell = told
      ? "Tell the user briefly where it stands."
      : `${read} to see where it stands and tell the user briefly.`;
    return `${thenNext(what, `${LIMIT_REACHED} ${tell}`)}\n\n${goalText}`;
  }
  const quietAfter = `then ${QUIET}`;
  const failed = actionable.at(-1)?.kind === "failed";
  const next = waiting
    ? `${read}. ${answer} If you answer it, ${quietAfter}.`
    : userStepped
      ? `The user stepped in: do not follow up on top of them. Tell them briefly where it stands against the goal only if that helps; otherwise ${QUIET}.`
      : [
          told
            ? `Decide whether the goal is met; read more with ${tool} only if its reply does not settle it.`
            : `${read} and decide whether the goal is met.`,
          failed
            ? `If the run before it did not also fail, send one follow-up with \`t3_thread_send\` to retry or work around it, ${quietAfter}; if it did, tell the user what went wrong.`
            : `If not, send one concrete follow-up with \`t3_thread_send\` (what is still short and what to do next), ${quietAfter}.`,
          "If it is met, tell the user briefly what was done and stop watching with `bot_watch_thread` (`watch: false`), unless the goal says to keep watching.",
          "If it needs something only the user can give, tell them plainly and keep watching: you are woken again when it next stops.",
        ].join(" ");
  return `${thenNext(what, next)}\n\n${goalText}`;
}

/**
 * What wakes a bot that watches every session for one it neither started nor was asked about: a
 * run that failed or a request for the user. A plain finished run waits for its next wake.
 */
export const wakesWatchAll = (wake: BotSessionWake) =>
  wake.kind === "failed" || wake.kind === "needs-input";

/** Sessions with new transitions while a bot watches all of them, waiting to wake it together. */
export interface WatchAllEntry {
  readonly session: WakeSession;
  readonly wakes: ReadonlyArray<BotSessionWake>;
}

/** Adds a session's transitions to a pending batch: one entry per session, each transition once. */
export function addToWatchAllBatch(
  batch: ReadonlyArray<WatchAllEntry>,
  entry: WatchAllEntry,
): ReadonlyArray<WatchAllEntry> {
  const existing = batch.find((candidate) => candidate.session.threadId === entry.session.threadId);
  if (existing === undefined) return [...batch, entry];
  const keys = new Set(existing.wakes.map((wake) => wake.key));
  const merged = {
    session: entry.session,
    wakes: [...existing.wakes, ...entry.wakes.filter((wake) => !keys.has(wake.key))],
  };
  return batch.map((candidate) => (candidate === existing ? merged : candidate));
}

const WATCH_ALL_LISTED = 12;

const titles = (entries: ReadonlyArray<WatchAllEntry>) => {
  const listed = entries.slice(0, WATCH_ALL_LISTED).map((entry) => `"${entry.session.title}"`);
  const more = entries.length - listed.length;
  return `${listed.join(", ")}${more > 0 ? ` and ${more} more` : ""}`;
};

/**
 * The prompt one batched wake for every session on the machine puts in the bot's thread.
 * `finished` are sessions that finished since its last wake without needing anyone.
 */
export function watchAllWakeText(
  batch: ReadonlyArray<WatchAllEntry>,
  finished: ReadonlyArray<WatchAllEntry> = [],
): string {
  const listed = batch.slice(0, WATCH_ALL_LISTED);
  const more = batch.length - listed.length;
  return [
    "You watch every session on this machine, and these changed:",
    ...listed.map((entry) => describeWakes(entry.session, entry.wakes)),
    ...(more > 0 ? [`And ${more} more.`] : []),
    ...(finished.length > 0
      ? [`Also finished since your last wake, needing nothing: ${titles(finished)}.`]
      : []),
    "",
    `Act on them as your instructions ask: read one with \`t3_thread_read\` when it matters, follow up with \`t3_thread_send\`, or tell the user what needs them. To answer a request, watch that session with \`bot_watch_thread\` first, and only if your instructions allow it. If none of it is worth the user's attention, ${QUIET}.`,
  ].join("\n");
}
