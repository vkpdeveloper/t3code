import type { Bot, RunId } from "@t3tools/contracts";

const BOT_NOTIFICATION_BODY_MAX_CHARS = 140;

export type BotRunOutcomes = ReadonlyMap<RunId, Bot["recentRuns"][number]["outcome"]>;

export function botRunOutcomes(bot: Pick<Bot, "recentRuns">): BotRunOutcomes {
  return new Map(bot.recentRuns.map((run) => [run.runId, run.outcome]));
}

/**
 * Unattended runs that just ended in a visible reply. A bot seen for the first time has nothing
 * new, so reconnecting or opening the app does not replay old replies; quiet and failed runs
 * never count.
 */
export function newBotReplies(previous: BotRunOutcomes | undefined, next: BotRunOutcomes): RunId[] {
  if (previous === undefined) return [];
  return [...next].flatMap(([runId, outcome]) =>
    outcome === "replied" && previous.get(runId) !== "replied" ? [runId] : [],
  );
}

/** A routine, webhook, page press or other bot started the thread's latest run, not the user. */
export function isUnattendedBotRun(bot: Pick<Bot, "recentRuns">, latestRunId: RunId | null) {
  return latestRunId !== null && bot.recentRuns.some((run) => run.runId === latestRunId);
}

export function botNotificationBody(text: string): string {
  const flat = text.replaceAll(/\s+/g, " ").trim();
  return flat.length <= BOT_NOTIFICATION_BODY_MAX_CHARS
    ? flat
    : `${flat.slice(0, BOT_NOTIFICATION_BODY_MAX_CHARS - 1).trimEnd()}…`;
}
