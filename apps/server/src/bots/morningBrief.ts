import type { BotMorningBrief } from "@t3tools/contracts/bot";
import * as DateTime from "effect/DateTime";

import { nextScheduledRunAt } from "../scheduledTasks/Schedule.ts";

const HOUR_MS = 60 * 60 * 1_000;
/** A server that was down at the brief's time still sends it this long after. */
export const MORNING_BRIEF_GRACE_MS = 4 * HOUR_MS;
/** How far back "the night" reaches from the brief's time. */
const MORNING_BRIEF_NIGHT_MS = 12 * HOUR_MS;

export const isTimeZone = (timeZone: string) => DateTime.zoneMakeNamed(timeZone)._tag === "Some";

/** The first brief time after `afterMs`, as wall time in the brief's zone. Null for an unknown zone. */
export function nextMorningBriefAt(brief: BotMorningBrief, afterMs: number): number | null {
  const zone = DateTime.zoneMakeNamed(brief.timeZone);
  if (zone._tag === "None") return null;
  const next = nextScheduledRunAt(
    { type: "fixed_time", timeOfDay: brief.time },
    DateTime.makeZonedUnsafe(afterMs, { timeZone: zone.value }),
  );
  return next === null ? null : DateTime.toEpochMillis(next);
}

/**
 * The brief time to send now, or null: the latest one at or before `nowMs`, within the grace
 * period, and after the last brief sent (or the time it was turned on).
 */
export function dueMorningBriefAt(
  brief: BotMorningBrief,
  lastAtMs: number,
  nowMs: number,
): number | null {
  const slot = nextMorningBriefAt(brief, Math.max(lastAtMs, nowMs - MORNING_BRIEF_GRACE_MS - 1));
  return slot !== null && slot <= nowMs ? slot : null;
}

/**
 * Where a brief's news starts: the evening before, or the last brief when one since was held back
 * (the bot was paused, off or at its cap). An hour over a day allows for a clock change.
 */
export const morningBriefSinceMs = (slotMs: number, lastAtMs: number) =>
  slotMs - lastAtMs > 25 * HOUR_MS ? lastAtMs : slotMs - MORNING_BRIEF_NIGHT_MS;

/** One thing a bot's night left, as the brief's prompt lists it. */
export type NightEvent =
  | {
      readonly kind: "session";
      readonly bot: string;
      readonly title: string;
      readonly state: "finished" | "failed" | "needs-you" | "working";
    }
  | {
      readonly kind: "runs";
      readonly bot: string;
      readonly replied: number;
      readonly failed: number;
    }
  /** A session a bot watching every session was not woken for when it finished. */
  | { readonly kind: "finished"; readonly title: string }
  | { readonly kind: "goal-met"; readonly bot: string; readonly title: string }
  | { readonly kind: "limit"; readonly bot: string };

const NIGHT_EVENTS_LISTED = 20;

const eventLine = (event: NightEvent) => {
  switch (event.kind) {
    case "session":
      return `- ${event.bot}'s session "${event.title}": ${event.state === "needs-you" ? "needs the user" : event.state}`;
    case "runs":
      return `- ${event.bot}: ${[
        event.replied > 0 ? `${event.replied} replied` : "",
        event.failed > 0 ? `${event.failed} failed` : "",
      ]
        .filter(Boolean)
        .join(", ")} on its own`;
    case "finished":
      return `- Session "${event.title}": finished`;
    case "goal-met":
      return `- ${event.bot}: goal met in "${event.title}"`;
    case "limit":
      return `- ${event.bot}: stopped at its daily limit`;
  }
};

/**
 * The wake that asks for the brief, with the night's events from every bot on this machine, or
 * all since the last brief when one was held back (see `morningBriefSinceMs`).
 */
export function morningBriefWakeText(
  events: ReadonlyArray<NightEvent>,
  period: "Overnight" | "Since your last brief" = "Overnight",
): string {
  const listed = events.slice(0, NIGHT_EVENTS_LISTED);
  return [
    "Morning brief: hand the night over to the user in a few short lines, in your voice. What finished, what needs them, what failed. Name sessions by title.",
    listed.length === 0
      ? "Nothing happened: say so in a few words (or stay quiet if the user asked for that)."
      : `${period}:\n${listed.map(eventLine).join("\n")}${events.length > listed.length ? `\n- ${events.length - listed.length} more` : ""}`,
  ].join("\n");
}
