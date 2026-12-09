import {
  type Bot,
  BOT_UI_ACTION_MESSAGE_ID_PREFIX,
  type BotPetBaseState,
  type OrchestrationV2ThreadShell,
  type OrchestrationV2TurnItem,
  type RunId,
} from "@t3tools/contracts";
import * as DateTime from "effect/DateTime";

import type { ThreadListStatus } from "./state/threadStatus.ts";

/** Base states that loop their frames; the rest hold a still frame unless hovered. */
export const BOT_PET_MOVING_STATES: ReadonlySet<string> = new Set<BotPetBaseState>([
  "thinking",
  "working",
  "searching",
  "talking",
]);

/** What the bot's running turn is doing now, read from its newest turn item when loaded. */
export type BotLiveActivity = "reasoning" | "tool" | "search" | "reply";

// A bot that has done nothing for this long dozes off.
const BOT_SLEEP_AFTER_MS = 30 * 60 * 1_000;

type LiveTurnItem = Pick<OrchestrationV2TurnItem, "type" | "runId" | "toolSurface"> & {
  readonly streaming?: boolean;
};

export function botLiveActivity(
  items: ReadonlyArray<{ readonly item: LiveTurnItem }>,
  activeRunId: RunId | null,
): BotLiveActivity | null {
  if (activeRunId === null) return null;
  const latest = items.findLast(({ item }) => item.runId === activeRunId)?.item;
  if (latest === undefined) return null;
  if (latest.type === "reasoning") return "reasoning";
  if (latest.type === "assistant_message") return latest.streaming === true ? "reply" : null;
  if (latest.type === "web_search" || latest.toolSurface === "browser") return "search";
  if (
    latest.type === "command_execution" ||
    latest.type === "file_change" ||
    latest.type === "file_search" ||
    latest.type === "dynamic_tool" ||
    latest.type === "subagent" ||
    latest.type === "todo_list"
  ) {
    return "tool";
  }
  return null;
}

export function resolveBotPetState(input: {
  readonly status: ThreadListStatus;
  readonly paused: boolean;
  readonly unreadCount: number;
  readonly hovered: boolean;
  readonly live: BotLiveActivity | null;
  /** When the bot last did anything; null if never. */
  readonly lastActiveAtMs: number | null;
  readonly nowMs: number;
}): BotPetBaseState {
  if (input.status === "approval" || input.status === "input" || input.status === "request")
    return "needs-you";
  if (input.status === "failed" || input.status === "limited") return "oops";
  if (input.status === "preparing" || input.status === "working" || input.status === "waiting") {
    if (input.live === "reply") return "talking";
    if (input.live === "search") return "searching";
    if (input.live === "tool") return "working";
    return input.live === "reasoning" || input.status === "preparing" ? "thinking" : "working";
  }
  if (input.hovered) return "greeting";
  if (input.unreadCount > 0) return "happy";
  if (
    input.paused ||
    (input.lastActiveAtMs !== null && input.nowMs - input.lastActiveAtMs > BOT_SLEEP_AFTER_MS)
  ) {
    return "sleeping";
  }
  return "idle";
}

/**
 * Unattended runs whose output stays out of the timeline: quiet ones, and running ones until
 * they settle, since a run may still decide to stay quiet.
 */
export function botHiddenRunIds(bot: Pick<Bot, "recentRuns">): ReadonlySet<RunId> {
  return new Set(
    bot.recentRuns.flatMap((run) =>
      run.outcome === "stayed_quiet" || run.outcome === "running" ? [run.runId] : [],
    ),
  );
}

/**
 * A routine's or page action's prompt is the bot's to read, not the user's: only the reply shows.
 * A run the bot kept quiet, or has not settled yet, shows nothing at all.
 */
export function isHiddenBotTurnItem(
  item: Pick<OrchestrationV2TurnItem, "type" | "runId"> & {
    readonly scheduledTaskId?: unknown;
    readonly messageId?: string;
  },
  hiddenRunIds: ReadonlySet<RunId>,
): boolean {
  if (
    item.type === "user_message" &&
    (item.scheduledTaskId !== undefined ||
      item.messageId?.startsWith(BOT_UI_ACTION_MESSAGE_ID_PREFIX) === true)
  ) {
    return true;
  }
  return item.runId !== null && hiddenRunIds.has(item.runId);
}

/**
 * New bot messages since the user last opened the thread: replies to unattended runs, plus the
 * latest reply to the user's own message. Running, quiet and failed unattended runs count for
 * nothing.
 */
export function botUnreadCount(input: {
  readonly recentRuns: Bot["recentRuns"];
  readonly lastVisitedAt: string | null | undefined;
  readonly latestRun: {
    readonly runId: RunId;
    readonly status: string;
    readonly completedAt: string | null;
  } | null;
}): number {
  const visitedMs =
    input.lastVisitedAt == null ? Number.NEGATIVE_INFINITY : Date.parse(input.lastVisitedAt);
  const after = (at: string | null) => at !== null && Date.parse(at) > visitedMs;
  const unattended = input.recentRuns.filter(
    (run) => run.outcome === "replied" && after(run.at),
  ).length;
  const latest = input.latestRun;
  const attendedReply =
    latest !== null &&
    latest.status === "completed" &&
    after(latest.completedAt) &&
    !input.recentRuns.some((run) => run.runId === latest.runId);
  return unattended + (attendedReply ? 1 : 0);
}

/**
 * Whether the thread's active run is writing its reply, from the shell alone: its latest visible
 * message is the assistant's and changed after the run started.
 */
export function botShellIsReplying(
  shell: Pick<
    OrchestrationV2ThreadShell,
    "activeRunId" | "activityRunStartedAt" | "latestVisibleMessage"
  >,
): boolean {
  const message = shell.latestVisibleMessage;
  const startedAt = shell.activityRunStartedAt;
  return (
    shell.activeRunId !== null &&
    message?.role === "assistant" &&
    startedAt != null &&
    DateTime.toEpochMillis(message.updatedAt) >= DateTime.toEpochMillis(startedAt)
  );
}
