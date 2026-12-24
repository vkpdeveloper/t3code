import type { Bot } from "@t3tools/contracts/bot";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";

import type * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import { isDislikeReaction } from "./botMessageReactions.ts";
import type * as BotStore from "./BotStore.ts";

/**
 * How the user took the updates a bot posted with nobody asking, per source (a routine, a
 * webhook, a watched session, another bot's requests). The bot reads one line of it when that
 * source wakes it next, so it speaks less where it is ignored and keeps going where it is answered.
 */

/** A message the user writes this soon after an update counts as a reply to it. */
export const UPDATE_REPLY_WINDOW_MS = 2 * 60 * 60 * 1_000;
/** The latest updates from one source the summary reads. */
export const UPDATES_READ_PER_SOURCE = 5;
// Fewer settled updates than this say nothing yet.
const MIN_SETTLED_UPDATES = 3;

export type UpdateSourceKind = "routine" | "webhook" | "session" | "bot";

/** The key a proactive run's activity is tagged with. `session:all` is every session here. */
export const updateSource = (kind: UpdateSourceKind, id: string) => `${kind}:${id}`;

export interface SourceUpdate {
  readonly finishedAtMs: number;
  /** The user's emoji on the update, if any. */
  readonly reaction: string | null;
  /** Whether the user wrote in the bot's chat soon after it. */
  readonly replied: boolean;
}

export type Engagement =
  | { readonly kind: "disliked" }
  | { readonly kind: "ignored"; readonly count: number; readonly opened: boolean }
  | { readonly kind: "engaged" };

type Take = "liked" | "disliked" | "opened" | "unopened" | "pending";

const takeOf = (update: SourceUpdate, lastVisitedAtMs: number | null, nowMs: number): Take => {
  if (update.reaction !== null && isDislikeReaction(update.reaction)) return "disliked";
  if (update.reaction !== null || update.replied) return "liked";
  // The user may still answer it.
  if (nowMs - update.finishedAtMs < UPDATE_REPLY_WINDOW_MS) return "pending";
  return lastVisitedAtMs !== null && lastVisitedAtMs >= update.finishedAtMs ? "opened" : "unopened";
};

/**
 * What the latest updates from one source (newest first) say, or null without enough of them.
 * A dislike outweighs as many likes; then a run of unanswered updates; then mostly answered ones.
 */
export function summarizeEngagement(
  updates: ReadonlyArray<SourceUpdate>,
  lastVisitedAtMs: number | null,
  nowMs: number,
): Engagement | null {
  const takes = updates
    .map((update) => takeOf(update, lastVisitedAtMs, nowMs))
    .filter((take) => take !== "pending");
  if (takes.length < MIN_SETTLED_UPDATES) return null;
  const liked = takes.filter((take) => take === "liked").length;
  const disliked = takes.filter((take) => take === "disliked").length;
  if (disliked > 0 && disliked >= liked) return { kind: "disliked" };
  const firstAnswered = takes.findIndex((take) => take === "liked" || take === "disliked");
  const ignored = takes.slice(0, firstAnswered === -1 ? takes.length : firstAnswered);
  if (ignored.length >= MIN_SETTLED_UPDATES) {
    return { kind: "ignored", count: ignored.length, opened: ignored.includes("opened") };
  }
  if (liked * 2 >= takes.length) return { kind: "engaged" };
  return null;
}

const sourceNoun = (source: string) => {
  if (source.startsWith("routine:")) return "this routine";
  if (source.startsWith("webhook:")) return "this webhook";
  if (source === "session:all") return "session news";
  if (source === "brief") return "the morning brief";
  if (source === "glance") return "your screen glances";
  if (source.startsWith("session:")) return "this session";
  return "this bot's requests";
};

/** The line the bot reads on its next wake from `source`. */
export function engagementLine(source: string, engagement: Engagement): string {
  const noun = sourceNoun(source);
  switch (engagement.kind) {
    case "disliked":
      return `The user disliked your recent updates on ${noun}; speak only if it really matters.`;
    case "ignored":
      return `Your last ${engagement.count} updates on ${noun} ${engagement.opened ? "got no reply" : "were never opened"}; speak only if something changed.`;
    case "engaged":
      return `The user usually answers your updates on ${noun}; keep them coming.`;
  }
}

/** The engagement line for a wake from `source`, or "" when there is nothing to say. */
export const engagementNote = Effect.fn("Bots.engagementNote")(function* (
  store: BotStore.BotStore["Service"],
  threads: Pick<ThreadManagementService.ThreadManagementService["Service"], "getThreadShell">,
  bot: Pick<Bot, "id" | "threadId">,
  source: string,
) {
  const updates = yield* store
    .recentSourceUpdates(bot.id, source, UPDATES_READ_PER_SOURCE)
    .pipe(Effect.orElseSucceed(() => []));
  if (updates.length < MIN_SETTLED_UPDATES) return "";
  const shell = yield* threads.getThreadShell(bot.threadId).pipe(Effect.orElseSucceed(() => null));
  const lastVisitedAt = shell?.lastVisitedAt ?? null;
  const engagement = summarizeEngagement(
    updates,
    lastVisitedAt === null ? null : DateTime.toEpochMillis(lastVisitedAt),
    DateTime.toEpochMillis(yield* DateTime.now),
  );
  return engagement === null ? "" : engagementLine(source, engagement);
});
