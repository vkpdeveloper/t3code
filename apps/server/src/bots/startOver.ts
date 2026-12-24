import type { OrchestrationV2Command } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";

import type * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";

const LONG_PAUSE_MS = 8 * 60 * 60 * 1_000;
// A new bot session already reads about 48k tokens of instructions and tools, so starting over
// pays only once the conversation is well past that.
const LARGE_CONTEXT_TOKENS = 80_000;

/**
 * Whether the user's message to a bot starts a fresh provider session. After a long pause the
 * provider's cache is gone, so its next turn would read the whole conversation again before the
 * first word. The chat keeps every message, and the session starts from the latest exchanges.
 */
export const startsOverAfterPause = Effect.fn("Bots.startsOverAfterPause")(function* (
  threads: ThreadManagementService.ThreadManagementService["Service"],
  command: Extract<OrchestrationV2Command, { readonly type: "message.dispatch" }>,
) {
  // Slash commands act on the session, and the rest continue work it holds.
  if (
    command.createdBy !== "user" ||
    command.freshContext !== undefined ||
    command.notification !== undefined ||
    command.sourcePlanRef !== undefined ||
    command.restartContinuationOfRunId !== undefined ||
    command.manualContinuationOfRunId !== undefined ||
    command.usageLimitContinuationOfRunId !== undefined ||
    command.text.trimStart().startsWith("/")
  )
    return false;
  const { runs, contextTransfers } = yield* threads.getThreadRecords(
    command.threadId,
    ["runs", "contextTransfers"],
    { contextTransferStatuses: ["pending"] },
  );
  // A fork or merge still to be applied refuses a fresh session.
  if (contextTransfers.length > 0) return false;
  if (runs.some((run) => run.completedAt === null && run.status !== "rolled_back")) return false;
  const last = runs.findLast(
    (run) => run.sideConversation !== true && run.status !== "rolled_back",
  );
  if (last?.completedAt == null || last.providerThreadId === null) return false;
  const now = yield* DateTime.now;
  if (now.epochMilliseconds - last.completedAt.epochMilliseconds < LONG_PAUSE_MS) return false;
  const { providerTurns } = yield* threads.getThreadRecords(command.threadId, ["providerTurns"], {
    providerTurnThreadIds: [last.providerThreadId],
    latestProviderTurnUsageOnly: true,
  });
  return (providerTurns[0]?.tokenUsage?.usedTokens ?? 0) >= LARGE_CONTEXT_TOKENS;
});
