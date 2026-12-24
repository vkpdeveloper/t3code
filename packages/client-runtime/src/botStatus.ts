import type { Bot } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { type BotStep, sameBotStep } from "@t3tools/shared/botChatActivity";

import { botWorkingSinceMs } from "./bots.ts";
import {
  resolveThreadListStatus,
  resolveThreadRequest,
  type ThreadListStatusInput,
} from "./state/threadStatus.ts";

/** What a bot is up to, the same on every surface. Kinds only: each client words them. */
export type BotStatus =
  | {
      readonly kind: "needs-you";
      /** Its "needs your OK" cards that wait. */
      readonly oks: number;
      /** The threads that wait on an approval or an answer; its own chat may be one. */
      readonly sessions: ReadonlyArray<ScopedThreadRef>;
    }
  | { readonly kind: "offline" }
  | {
      readonly kind: "working";
      /** Null where its thread is not loaded; `withBotStep` fills it in. */
      readonly step: BotStep | null;
      readonly sinceMs: number | null;
    }
  | { readonly kind: "paused" }
  | { readonly kind: "ready" };

const OFFLINE: BotStatus = { kind: "offline" };
const PAUSED: BotStatus = { kind: "paused" };
export const BOT_READY: BotStatus = { kind: "ready" };

export function resolveBotStatus(input: {
  readonly bot: Pick<Bot, "pendingOks" | "paused">;
  /** The bot's own thread; null until this client has it. */
  readonly shell: ThreadListStatusInput | null;
  readonly threadRef: ScopedThreadRef;
  readonly waitingSessions: ReadonlyArray<ScopedThreadRef>;
  readonly machineAway: boolean;
}): BotStatus {
  const { bot, shell } = input;
  const oks = bot.pendingOks ?? 0;
  const sessions =
    shell !== null && resolveThreadRequest(shell) !== null
      ? [input.threadRef, ...input.waitingSessions]
      : input.waitingSessions;
  if (oks > 0 || sessions.length > 0) return { kind: "needs-you", oks, sessions };
  if (input.machineAway) return OFFLINE;
  if (shell !== null) {
    const status = resolveThreadListStatus(shell);
    if (
      shell.runtime?.activeRunId != null ||
      status === "preparing" ||
      status === "working" ||
      status === "waiting"
    ) {
      return { kind: "working", step: null, sinceMs: botWorkingSinceMs([shell]) };
    }
  }
  return bot.paused ? PAUSED : BOT_READY;
}

/** Adds what a working bot does now, for a screen that has its thread loaded. */
export function withBotStep(status: BotStatus, step: BotStep | null): BotStatus {
  return status.kind === "working" && step !== null ? { ...status, step } : status;
}

export function sameBotStatus(left: BotStatus, right: BotStatus): boolean {
  if (left.kind === "needs-you" && right.kind === "needs-you") {
    return (
      left.oks === right.oks &&
      left.sessions.length === right.sessions.length &&
      left.sessions.every(
        (ref, index) =>
          ref.threadId === right.sessions[index]!.threadId &&
          ref.environmentId === right.sessions[index]!.environmentId,
      )
    );
  }
  if (left.kind === "working" && right.kind === "working") {
    return left.sinceMs === right.sinceMs && sameBotStep(left.step, right.step);
  }
  return left.kind === right.kind;
}

/** Whole minutes it has worked, to show beside its step; null before the first. */
export function botWorkingMinutes(sinceMs: number | null, nowMs: number): number | null {
  if (sinceMs === null) return null;
  const minutes = Math.floor((nowMs - sinceMs) / 60_000);
  return minutes < 1 ? null : minutes;
}

/** Where a bot sorts: it needs the user, has something new, works, or neither. */
export function botOrderRank(status: BotStatus, unread: number): number {
  if (status.kind === "needs-you") return 0;
  if (unread > 0) return 1;
  return status.kind === "working" ? 2 : 3;
}

/**
 * The order to draw while someone looks at the list: as `held`, without bots that are gone and
 * with new ones last, so nothing moves under a finger. A null `held` takes the live order.
 */
export function holdBotOrder(
  held: ReadonlyArray<string> | null,
  live: ReadonlyArray<string>,
): ReadonlyArray<string> {
  if (held === null) return live;
  const present = new Set(live);
  const known = new Set(held);
  if (held.length === live.length && held.every((key) => present.has(key))) return held;
  return [...held.filter((key) => present.has(key)), ...live.filter((key) => !known.has(key))];
}
