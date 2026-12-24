import type { RunId } from "@t3tools/contracts/baseSchemas";
import type {
  OrchestrationV2ProviderThread,
  OrchestrationV2Run,
  OrchestrationV2TurnItem,
} from "@t3tools/contracts/orchestrationV2";

import { cancelledBeforeStart } from "./RestartBackgroundNote.ts";

/**
 * A side conversation (`sideConversation` on a fresh run, a bot's unattended wake) starts a new
 * provider session, so what it reads stays small however long the thread is. It starts from the
 * thread's latest exchanges, and the thread's own conversation hears what side conversations said
 * on its next turn. Both are capped here.
 */
export const SIDE_CONTEXT_MAX_BYTES = 8_000;
const MESSAGE_MAX_CHARS = 1_500;
const RECENT_EXCHANGES = 6;
// Quiet runs have no reply, so a few more runs are read than exchanges are kept.
const RECENT_RUNS_READ = 12;
const MISSED_RUNS_READ = 40;

type PlanRun = Pick<
  OrchestrationV2Run,
  | "id"
  | "ordinal"
  | "status"
  | "startedAt"
  | "restartContinuationOfRunId"
  | "providerThreadId"
  | "userMessageId"
  | "freshContext"
  | "sideConversation"
  | "recentContext"
>;

export type SideContextPlan =
  | { readonly kind: "recent"; readonly runIds: ReadonlyArray<RunId> }
  | {
      readonly kind: "missed";
      readonly runIds: ReadonlyArray<RunId>;
      /** Older missed runs left out to keep the note small. */
      readonly omitted: number;
    };

const isSideStart = (run: PlanRun) => run.freshContext === true && run.sideConversation === true;

/**
 * Which earlier runs a starting run is told about, or null. A side conversation, or a bot's
 * conversation starting over, reads the latest runs; any other run reads the side conversations'
 * runs since its own session last took a prompt (slash commands such as `/compact` take none).
 */
export function sideContextPlan(input: {
  readonly run: PlanRun;
  readonly runs: ReadonlyArray<PlanRun>;
  readonly providerThreads: ReadonlyArray<
    Pick<OrchestrationV2ProviderThread, "id" | "firstRunOrdinal">
  >;
  readonly slashCommandMessageIds: ReadonlySet<string>;
  /** Runs before the user's latest fresh start were cleared from the thread's conversation. */
  readonly contextBoundary: number;
}): SideContextPlan | null {
  const { run } = input;
  const earlier = input.runs
    .filter(
      (source) =>
        source.ordinal < run.ordinal &&
        source.ordinal >= input.contextBoundary &&
        (source.status === "completed" || source.status === "interrupted"),
    )
    .toSorted((left, right) => left.ordinal - right.ordinal);
  if (run.freshContext === true) {
    if (!isSideStart(run) && run.recentContext !== true) return null;
    const runIds = earlier.slice(-RECENT_RUNS_READ).map((source) => source.id);
    return runIds.length === 0 ? null : { kind: "recent", runIds };
  }
  if (run.providerThreadId === null) return null;
  const sideStartOrdinals = new Set(input.runs.filter(isSideStart).map((source) => source.ordinal));
  const sideThreadIds = new Set(
    input.providerThreads
      .filter(
        (thread) =>
          thread.firstRunOrdinal !== null && sideStartOrdinals.has(thread.firstRunOrdinal),
      )
      .map((thread) => thread.id),
  );
  if (sideThreadIds.size === 0) return null;
  let lastSeen: number | undefined;
  for (const source of input.runs) {
    if (
      source.providerThreadId === run.providerThreadId &&
      source.ordinal < run.ordinal &&
      source.status !== "queued" &&
      !cancelledBeforeStart(source) &&
      !input.slashCommandMessageIds.has(source.userMessageId)
    ) {
      lastSeen = Math.max(lastSeen ?? 0, source.ordinal);
    }
  }
  // A session's first run is caught up by a context handoff, not by this note.
  if (lastSeen === undefined) return null;
  const missed = earlier.filter(
    (source) =>
      source.ordinal > lastSeen &&
      source.providerThreadId !== null &&
      source.providerThreadId !== run.providerThreadId &&
      sideThreadIds.has(source.providerThreadId),
  );
  if (missed.length === 0) return null;
  return {
    kind: "missed",
    runIds: missed.slice(-MISSED_RUNS_READ).map((source) => source.id),
    omitted: Math.max(0, missed.length - MISSED_RUNS_READ),
  };
}

const byteLength = (text: string) => Buffer.byteLength(text, "utf8");

function clip(text: string): string {
  const trimmed = text.trim();
  if (trimmed.length <= MESSAGE_MAX_CHARS) return trimmed;
  return `${Array.from(trimmed.slice(0, MESSAGE_MAX_CHARS)).slice(0, -1).join("")}... [cut]`;
}

function speaker(item: Extract<OrchestrationV2TurnItem, { readonly type: "user_message" }>) {
  if (item.scheduledTaskId !== undefined) return "Scheduled task";
  return item.createdBy === "user" ? "User" : "T3 Code";
}

/**
 * The plan's runs as plain text ahead of the run's prompt, newest kept first within the byte cap.
 * Runs without a reply (a run that stayed quiet) are left out. Empty when nothing is left.
 */
export function renderSideContext(
  plan: SideContextPlan,
  items: ReadonlyArray<OrchestrationV2TurnItem>,
): string {
  const exchanges: Array<string> = [];
  for (const runId of plan.runIds) {
    const lines: Array<string> = [];
    let replied = false;
    for (const item of items) {
      if (item.runId !== runId) continue;
      if (item.type === "user_message") lines.push(`[${speaker(item)}] ${clip(item.text)}`);
      if (item.type === "assistant_message" && item.text.trim() !== "") {
        lines.push(`[You] ${clip(item.text)}`);
        replied = true;
      }
    }
    if (replied) exchanges.push(lines.join("\n"));
  }
  const candidates = plan.kind === "recent" ? exchanges.slice(-RECENT_EXCHANGES) : exchanges;
  const [open, intro, close] =
    plan.kind === "recent"
      ? [
          "<recent_conversation>",
          "This run starts in a fresh session. The latest exchanges in this thread, oldest first; long messages are cut. When something older matters, look it up in this thread with `t3_thread_read`:",
          "</recent_conversation>",
        ]
      : [
          "<while_you_were_away>",
          "Since your last turn, these runs happened in this thread in a separate session, oldest first. The user may refer to them:",
          "</while_you_were_away>",
        ];
  let budget = SIDE_CONTEXT_MAX_BYTES - byteLength(`${open}\n${intro}\n\n${close}`) - 64;
  const kept: Array<string> = [];
  for (const exchange of candidates.toReversed()) {
    const cost = byteLength(exchange) + 2;
    if (cost > budget) break;
    kept.unshift(exchange);
    budget -= cost;
  }
  const omitted = (plan.kind === "missed" ? plan.omitted : 0) + candidates.length - kept.length;
  if (kept.length === 0) return "";
  return [
    open,
    intro,
    ...(omitted > 0 && plan.kind === "missed" ? [`(${omitted} earlier runs not shown.)`] : []),
    kept.join("\n\n"),
    close,
  ].join("\n");
}
