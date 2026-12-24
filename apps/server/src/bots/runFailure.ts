import type { BotRunFailure } from "@t3tools/contracts/bot";
import {
  type OrchestrationV2Run,
  type OrchestrationV2TurnItem,
  RUN_STOPPED_BY_USER_REASON,
} from "@t3tools/contracts/orchestrationV2";
import { botFailureReason } from "@t3tools/shared/botNotifications";
import { latestRootProviderFailure } from "@t3tools/shared/orchestrationV2ThreadError";

// The thread keeps the provider's words in full.
const FAILURE_MESSAGE_MAX_LENGTH = 300;

const clip = (message: string) => {
  const text = message.trim();
  return text.length > FAILURE_MESSAGE_MAX_LENGTH
    ? `${text.slice(0, FAILURE_MESSAGE_MAX_LENGTH - 1).trimEnd()}…`
    : text;
};

/** Why a run ended without an answer, from the run and its error and interrupt items. */
export function runFailure(
  run: OrchestrationV2Run,
  turnItems: ReadonlyArray<OrchestrationV2TurnItem>,
): Omit<BotRunFailure, "about"> {
  // Everything but a failure is a run cut short: a stop, or a restart that did not continue it.
  if (run.status !== "failed") {
    const byUser = turnItems.some(
      (item) =>
        item.type === "run_interrupt_request" &&
        item.runId === run.id &&
        item.stoppedBy === undefined &&
        item.message === RUN_STOPPED_BY_USER_REASON,
    );
    return { reason: "stopped", message: "", retryable: true, ...(byUser ? { byUser } : {}) };
  }
  const failure = latestRootProviderFailure(run, turnItems);
  const reason =
    failure?.code === "unauthorized"
      ? "sign_in"
      : botFailureReason(failure?.class, failure?.message ?? "");
  return {
    reason,
    message: clip(failure?.message ?? ""),
    retryable: true,
    ...(reason === "usage_limit" && failure?.resetAt != null ? { resetsAt: failure.resetAt } : {}),
  };
}
