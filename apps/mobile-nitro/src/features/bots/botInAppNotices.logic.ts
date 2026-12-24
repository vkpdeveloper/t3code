import type { ThreadRunSummary } from "@t3tools/client-runtime/state/models";
import {
  effectiveSnoozed,
  type ThreadSnoozeShell,
} from "@t3tools/client-runtime/state/thread-settled";
import {
  resolveThreadListStatus,
  type ThreadListStatusInput,
} from "@t3tools/client-runtime/state/thread-status";
import type { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import {
  type BotRunOutcomes,
  botNotificationThreadIds,
  botRunOutcomes,
  isUnattendedBotRun,
  newBotNotification,
} from "@t3tools/shared/botNotifications";
import { botNotificationText, botWaitingText } from "@t3tools/shared/botNotificationsCopy";

import type { MessageResolver } from "../../i18n/messages.ts";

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
    readonly latestRun: Pick<ThreadRunSummary, "runId" | "status" | "requestedAt"> | null;
  };

export interface BotAnnouncement {
  /** What it waits on or reports; null shows what it last said. */
  readonly notice: string | null;
  readonly needsYou: boolean;
  /** Where Open leads: its chat, or a session it watches that waits on the user. */
  readonly openThreadId: ThreadId;
  /** Its chat and any session the news is about; with one of them open, the card stays away. */
  readonly threadIds: ReadonlyArray<ThreadId>;
}

/**
 * What a bot has to say since `previous`, as the web app's notifications decide it: a request in
 * its own chat, then an unattended run's outcome, then its reply to the user. First sight of a
 * bot or of its chat announces nothing, so opening the app does not replay old news.
 */
export function observeBotForNotice(
  previous: BotNoticeMemory | undefined,
  bot: Pick<Bot, "threadId" | "recentRuns" | "muted">,
  shell: BotNoticeShell | null,
  nowMs: number,
  /** English when absent. */
  resolve?: MessageResolver,
): { readonly memory: BotNoticeMemory; readonly announcement: BotAnnouncement | null } {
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
  const announce = (announcement: BotAnnouncement) => ({ memory, announcement });
  const seenBefore = previous.shellSeen;

  if (seenBefore && request !== null && memory.attention !== previous.attention) {
    return announce({
      notice: botWaitingText(request, resolve),
      needsYou: true,
      openThreadId: bot.threadId,
      threadIds: [bot.threadId],
    });
  }
  const snoozed = shell !== null && effectiveSnoozed(shell, { now: new Date(nowMs).toISOString() });
  const found = newBotNotification(previous.outcomes, bot);
  if (found !== null) {
    const { notification } = found;
    const needsYou = notification.kind === "needs_you";
    if (needsYou || !snoozed) {
      return announce({
        notice: botNotificationText(notification, resolve),
        needsYou,
        openThreadId: needsYou ? notification.threadId : bot.threadId,
        threadIds: botNotificationThreadIds(bot.threadId, notification),
      });
    }
  }
  // A run the user asked for that just finished: the reply itself is the news.
  if (
    seenBefore &&
    run !== null &&
    memory.runCompleted &&
    !(previous.runId === run.runId && previous.runCompleted) &&
    !isUnattendedBotRun(bot, run.runId) &&
    !bot.muted &&
    !snoozed
  ) {
    return announce({
      notice: null,
      needsYou: false,
      openThreadId: bot.threadId,
      threadIds: [bot.threadId],
    });
  }
  return { memory, announcement: null };
}
