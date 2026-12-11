import type { VoiceInputPhase } from "@t3tools/client-runtime/voice-input";
import {
  type BotCalling,
  type BotRecentRun,
  type BuiltInBotPetId,
  isBuiltInBotPetId,
} from "@t3tools/contracts";

/** What the pet's microphone is doing for the overlay, or null when it is not recording. */
export function desktopPetVoice(phase: VoiceInputPhase): "listening" | "transcribing" | null {
  if (phase === "preparing" || phase === "recording") return "listening";
  if (phase === "transcribing" || phase === "post-processing") return "transcribing";
  return null;
}

/** A reply as plain text for a bubble, without Markdown marks. */
export function plainReply(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s*(?:[-*+]|\d+\.)\s+/gm, "")
    .replace(/[`*_#>|~]+/g, "")
    .replace(/[ \t]+/g, " ")
    .trim();
}

export function firstParagraph(text: string): string {
  return (text.split(/\n\s*\n/).find((part) => part.trim() !== "") ?? "")
    .replace(/\s+/g, " ")
    .trim();
}

const SHORT_LIMIT = 90;
const MEDIUM_LIMIT = 280;
const MAX_SHOWN_MS = 20_000;

export interface BubbleTier {
  readonly text: string;
  /** Shown width in CSS pixels, before the pet's text scale. */
  readonly width: 260 | 300;
  /** How long it stays before folding into an unread dot. */
  readonly ms: number;
  /** Longer than a bubble holds: the rest is in the chat, behind a More link. */
  readonly more: boolean;
}

const readingMs = (text: string) => Math.min(MAX_SHOWN_MS, 6_000 + 50 * text.length);

/**
 * How a reply shows above the pet. A short one in a small bubble, up to a few lines in a wider
 * one, and a long one by its opening paragraph, cut only between sentences, with More.
 */
export function bubbleTier(reply: string): BubbleTier {
  const text = reply.replace(/\s+/g, " ").trim();
  if (text.length <= SHORT_LIMIT) return { text, width: 260, ms: readingMs(text), more: false };
  if (text.length <= MEDIUM_LIMIT) return { text, width: 300, ms: readingMs(text), more: false };
  const opening = firstParagraph(reply);
  const sentences = opening.match(/[^.!?]+(?:[.!?]+["')\]]*\s*|$)/g) ?? [opening];
  let shown = "";
  for (const sentence of sentences) {
    if (shown !== "" && (shown + sentence).trim().length > MEDIUM_LIMIT) break;
    shown += sentence;
  }
  shown = shown.trim();
  return { text: shown, width: 300, ms: readingMs(shown), more: true };
}

export type PetRoam = "walk" | "flutter" | "swim";

const ROAMS: Record<BuiltInBotPetId, PetRoam> = {
  cat: "walk",
  dog: "walk",
  "guinea-pig": "walk",
  rabbit: "walk",
  hamster: "walk",
  mouse: "walk",
  parrot: "flutter",
  goldfish: "swim",
};

/** How a pet moves around on its own. A custom pet walks. */
export function petRoam(petId: string): PetRoam {
  return isBuiltInBotPetId(petId) ? ROAMS[petId] : "walk";
}

/** The row a strolling pet plays: no sheet has a walk row, so each uses its busiest motion. */
export const ROAM_STATES: Record<PetRoam, string> = {
  walk: "searching",
  flutter: "happy",
  swim: "working",
};

/** Pixels per second. */
const ROAM_SPEEDS: Record<PetRoam, number> = { walk: 60, flutter: 160, swim: 24 };

/** Waits between two strolls, so a resting pet wakes a few times a minute at most. */
export function roamDelayMs(random: () => number): number {
  return 20_000 + Math.round(random() * 40_000);
}

/**
 * The next stroll: land pets go sideways along the ground, the parrot hops somewhere near, the
 * goldfish drifts a little. The desktop keeps it on screen.
 */
export function roamMove(
  roam: PetRoam,
  random: () => number,
): { readonly dx: number; readonly dy: number; readonly ms: number } {
  const direction = random() < 0.5 ? -1 : 1;
  const dx =
    direction *
    (roam === "swim"
      ? 16 + random() * 24
      : roam === "walk"
        ? 80 + random() * 160
        : 60 + random() * 200);
  const dy = roam === "flutter" ? (random() - 0.5) * 120 : 0;
  const ms = Math.round((Math.hypot(dx, dy) / ROAM_SPEEDS[roam]) * 1_000);
  return { dx: Math.round(dx), dy: Math.round(dy), ms };
}

export const CALL_SLOW_MS = 45_000;
export const CALL_FORGET_MS = 10 * 60_000;

/** Where the pet's call to another bot stands, as its server reports it. Null: nothing to show. */
export function callPhase(
  calling: Pick<BotCalling, "phase" | "since">,
  nowMs: number,
): "calling" | "answering" | "slow" | "failed" | null {
  if (calling.phase === "failed") return "failed";
  const elapsedMs = nowMs - Date.parse(calling.since);
  if (elapsedMs > CALL_FORGET_MS) return null;
  if (calling.phase === "calling") return "calling";
  return elapsedMs >= CALL_SLOW_MS ? "slow" : "answering";
}

const BRIEF_FRESH_MS = 12 * 60 * 60_000;
/** Without keyboard or mouse input this long, the user is away and the brief waits. */
export const BRIEF_AWAY_AFTER_SECONDS = 120;
export const BRIEF_PRESENCE_POLL_MS = 20_000;

/**
 * The bot's latest morning brief while the user has not seen it: still running, or `ready` once
 * it replied. Only while it is the thread's latest run, so a reply the user already answered, a
 * quiet or failed brief, or one from an earlier day is not shown.
 */
export function unseenBrief(
  runs: ReadonlyArray<Pick<BotRecentRun, "runId" | "trigger" | "outcome" | "at">>,
  latestRunId: string | null,
  seenRunId: string | null,
  nowMs: number,
): { readonly runId: string; readonly ready: boolean } | null {
  const brief = runs.find((run) => run.trigger === "brief");
  if (brief === undefined || brief.runId !== latestRunId || brief.runId === seenRunId) return null;
  if (brief.outcome !== "running" && brief.outcome !== "replied") return null;
  if (nowMs - Date.parse(brief.at) > BRIEF_FRESH_MS) return null;
  return { runId: brief.runId, ready: brief.outcome === "replied" };
}
