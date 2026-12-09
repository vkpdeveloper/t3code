import type { OrchestrationV2ThreadShell } from "@t3tools/contracts";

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
    return { kind: "needs-input", key: `request:${request.id}`, detail: request.kind };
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

/** The prompt a wake puts in the bot's thread. */
export function botSessionWakeText(input: {
  readonly wake: BotSessionWake;
  readonly title: string;
  readonly threadId: string;
}): string {
  const subject = `The session "${input.title}" (thread ${input.threadId})`;
  const what =
    input.wake.kind === "finished"
      ? "finished."
      : input.wake.kind === "failed"
        ? `ended as ${input.wake.detail}.`
        : input.wake.detail === "user_input"
          ? "is waiting for an answer to a question."
          : "is waiting for an approval.";
  const next =
    input.wake.kind === "needs-input"
      ? "Read it with `t3_thread_read`, then tell the user what it needs."
      : "Read it with `t3_thread_read`, then tell the user the outcome or follow up with `t3_thread_send`.";
  return `${subject} ${what} ${next}`;
}
