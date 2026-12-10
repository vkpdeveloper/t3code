import {
  BOT_WATCH_DAILY_FOLLOW_UP_LIMIT,
  type OrchestrationV2ThreadShell,
} from "@t3tools/contracts";

export interface BotSessionWake {
  readonly kind: "finished" | "failed" | "needs-input";
  /** Names the transition, so one finished run or one open request wakes the bot once. */
  readonly key: string;
  /** The run status or request kind, for the wake's text. */
  readonly detail: string;
}

/** What a watched thread asks of the bot now, or null while it works or rests. */
export function botSessionWake(
  shell: Pick<
    OrchestrationV2ThreadShell,
    "status" | "activeRunId" | "latestRunId" | "pendingRuntimeRequest"
  >,
): BotSessionWake | null {
  const request = shell.pendingRuntimeRequest;
  // A question the run keeps working past does not need the bot yet.
  if (request !== null && request.blocking !== false) {
    // A user-only request is a card such as a secret, not a provider question or approval.
    const detail = request.userOnly === true ? "user_only" : request.kind;
    return { kind: "needs-input", key: `request:${request.id}`, detail };
  }
  if (shell.activeRunId !== null || shell.latestRunId === null) return null;
  switch (shell.status) {
    case "completed":
      return { kind: "finished", key: `run:${shell.latestRunId}`, detail: shell.status };
    case "failed":
    case "interrupted":
    case "cancelled":
      return { kind: "failed", key: `run:${shell.latestRunId}`, detail: shell.status };
    default:
      return null;
  }
}

export const shouldWakeBot = (
  wake: BotSessionWake | null,
  lastWakeKey: string | null,
): wake is BotSessionWake => wake !== null && wake.key !== lastWakeKey;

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

/** The prompt a wake puts in the bot's thread. */
export function botSessionWakeText(input: {
  readonly wake: BotSessionWake;
  readonly title: string;
  readonly threadId: string;
  readonly goal: string | null;
  readonly limitReached?: boolean;
}): string {
  const subject = `The session "${input.title}" (thread ${input.threadId})`;
  const what =
    input.wake.kind === "finished"
      ? "finished."
      : input.wake.kind === "failed"
        ? `ended as ${input.wake.detail}.`
        : input.wake.detail === "user_input"
          ? "is waiting for an answer to a question."
          : input.wake.detail === "user_only"
            ? "is waiting on a card for the user, such as a secret."
            : "is waiting for an approval.";
  const answer =
    "Answer it with `bot_answer_request`, or `bot_give_secret` for a secret, only if your instructions from the user allow it; otherwise tell the user what it needs.";
  if (input.goal === null) {
    const next =
      input.wake.kind === "needs-input"
        ? `Read it with \`t3_thread_read\`. ${answer}`
        : "Read it with `t3_thread_read`, then tell the user the outcome or follow up with `t3_thread_send`.";
    return `${subject} ${what} ${next}`;
  }
  const goal = `Its goal:\n${input.goal}`;
  if (input.limitReached === true) {
    return `${subject} ${what} You have followed it up ${BOT_WATCH_DAILY_FOLLOW_UP_LIMIT} times today, the daily limit, so you will not be woken for it again today. Do not follow up. Read where it stands with \`t3_thread_read\` and tell the user briefly.\n\n${goal}`;
  }
  const quiet = "then call `bot_stay_quiet` and end the turn";
  const next =
    input.wake.kind === "needs-input"
      ? `Read it with \`t3_thread_read\`. ${answer} If you answer it, ${quiet}.`
      : [
          "Read the latest result with `t3_thread_read` and decide whether the goal is met.",
          input.wake.kind === "failed"
            ? `If the run before it did not also fail, send one follow-up with \`t3_thread_send\` to retry or work around it, ${quiet}; if it did, tell the user what went wrong.`
            : `If not, send one concrete follow-up with \`t3_thread_send\` (what is still short and what to do next), ${quiet}.`,
          "If it is met, tell the user briefly what was done and stop watching with `bot_watch_thread` (`watch: false`), unless the goal says to keep watching.",
          "If it needs something only the user can give, tell them plainly.",
        ].join(" ");
  return `${subject} ${what} ${next}\n\n${goal}`;
}
