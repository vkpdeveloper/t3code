import type { VoiceInputPhase } from "@t3tools/client-runtime/voice-input";
import type { Bot, BotCalling, BotRecentRun } from "@t3tools/contracts/bot";
import { type BuiltInBotPetId, isBuiltInBotPetId } from "@t3tools/contracts/botPets";
import { inBotQuietHours } from "@t3tools/shared/botNotifications";

/** What the pet's microphone is doing for the overlay, or null when it is not recording. */
export function desktopPetVoice(phase: VoiceInputPhase): "listening" | "transcribing" | null {
  if (phase === "preparing" || phase === "recording") return "listening";
  if (phase === "transcribing" || phase === "post-processing") return "transcribing";
  return null;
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

export type PetRoam = "walk" | "hop" | "flutter" | "swim";

const ROAMS: Record<BuiltInBotPetId, PetRoam> = {
  cat: "walk",
  dog: "walk",
  "guinea-pig": "hop",
  rabbit: "hop",
  hamster: "hop",
  mouse: "hop",
  parrot: "flutter",
  goldfish: "swim",
};

/** How a pet moves around on its own. A custom pet hops, which suits any sitting pose. */
export function petRoam(petId: string): PetRoam {
  return isBuiltInBotPetId(petId) ? ROAMS[petId] : "hop";
}

/** The row a strolling pet plays without a walk cycle: the cat and dog stand up, small pets sit. */
const ROAM_STATES: Record<PetRoam, string> = {
  walk: "happy",
  hop: "idle",
  flutter: "happy",
  swim: "working",
};

type SheetStates = {
  readonly base: { readonly states: ReadonlyArray<string> };
  readonly overlay: { readonly states: ReadonlyArray<string> } | null;
};

const sheetHas = (visual: SheetStates, state: string) =>
  visual.base.states.includes(state) || visual.overlay?.states.includes(state) === true;

/** Whether the pet's sheet draws a walk cycle (legs, wings or fins moving in place). */
export const hasWalkCycle = (visual: SheetStates) => sheetHas(visual, "walking");

/**
 * A resting pet's next small motion: its own resting row (a blink, a stretch, a tail flick) where
 * its sheet draws one, else a calm idle or a look around.
 */
export function fidgetState(visual: SheetStates, random: () => number): string {
  if (sheetHas(visual, "resting")) return "resting";
  return random() < 0.65 ? "idle" : "searching";
}

/**
 * The row a strolling pet plays: its walk cycle where its sheet has one. Otherwise a stand-in
 * pose, and the overlay adds a step, hop, flutter or sway.
 */
export function roamState(roam: PetRoam, visual: Parameters<typeof hasWalkCycle>[0]): string {
  return hasWalkCycle(visual) ? "walking" : ROAM_STATES[roam];
}

/** Pixels per second. */
const ROAM_SPEEDS: Record<PetRoam, number> = { walk: 60, hop: 70, flutter: 160, swim: 24 };

/** Waits between two strolls, so a resting pet wakes a few times a minute at most. */
export function roamDelayMs(random: () => number): number {
  return 20_000 + Math.round(random() * 40_000);
}

/** Waits between two small idle moments (a blink, a look around), so a resting pet looks alive. */
export function fidgetDelayMs(random: () => number): number {
  return 5_000 + Math.round(random() * 6_000);
}

/** The next stroll: sideways along the bottom of the screen. The desktop keeps it on screen. */
export function roamMove(
  roam: PetRoam,
  random: () => number,
): { readonly dx: number; readonly ms: number } {
  const direction = random() < 0.5 ? -1 : 1;
  const distance =
    roam === "swim"
      ? 16 + random() * 24
      : roam === "flutter"
        ? 60 + random() * 200
        : 80 + random() * 160;
  const dx = Math.round(direction * distance);
  return { dx, ms: Math.round((Math.abs(dx) / ROAM_SPEEDS[roam]) * 1_000) };
}

/** A walk of `dx` at the pet's own pace, such as over to the window the user moved to. */
export function followMove(
  roam: PetRoam,
  dx: number,
): { readonly dx: number; readonly ms: number } {
  return { dx, ms: Math.round((Math.abs(dx) / ROAM_SPEEDS[roam]) * 1_000) };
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

/**
 * Whether the pet says what its bot brought up on its own: not while the bot is muted or in its
 * quiet hours, but always the morning brief, which has a time the user chose.
 */
export function petSpeaksUp(
  bot: Pick<Bot, "muted" | "quietHours" | "recentRuns">,
  latestRunId: string | null,
  saidAtMs: number,
): boolean {
  const isBrief = bot.recentRuns.some(
    (run) => run.runId === latestRunId && run.trigger === "brief",
  );
  return isBrief || !(bot.muted || inBotQuietHours(bot.quietHours, saidAtMs));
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
