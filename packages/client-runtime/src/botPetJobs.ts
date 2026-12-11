import {
  BOT_PET_BASE_STATES,
  BOT_PET_IMAGE_TIMEOUT_MINUTES,
  isBotPetJobActive,
  type BotPetBaseState,
  type BotPetDrawFailure,
  type BotPetDrawnWith,
  type BotPetJob,
  type CustomBotPet,
} from "@t3tools/contracts";
import { mFallback, msg, part, plural, type M, type Msg } from "gt-i18n";

/** How long Codex usually takes on one pet image, for setting expectations, not a promise. */
const USUAL_IMAGE_MINUTES = { min: 1, max: 3 } as const;

const MINUTE_MS = 60_000;

const BASE_STATE_LABELS: Readonly<Record<BotPetBaseState, string | Msg>> = {
  idle: msg({ context: "a pet's motion" })`Resting`,
  sleeping: msg({ context: "a pet's motion" })`Sleeping`,
  greeting: msg({ context: "a pet's motion" })`Waving`,
  thinking: msg({ context: "a pet's motion" })`Thinking`,
  working: msg({ context: "a pet's motion" })`Working`,
  searching: msg({ context: "a pet's motion" })`Searching`,
  talking: msg({ context: "a pet's motion" })`Talking`,
  happy: msg({ context: "a pet's motion" })`Happy`,
  "needs-you": msg({ context: "a pet's motion" })`Needs you`,
  oops: msg({ context: "a pet's motion" })`Oops`,
  calling: msg({ context: "a pet's motion" })`Calling`,
  answering: msg({ context: "a pet's motion" })`Answering`,
};

export interface BotPetJobMotion {
  readonly state: BotPetBaseState;
  readonly label: string;
  readonly status: "drawn" | "drawing" | "waiting";
}

/**
 * A new pet's motions, one image each. A job that draws only the missing ones counts the rest as
 * drawn. Null for a learned motion, which is one image.
 */
export function botPetJobMotions(
  job: BotPetJob,
  resolve: M = mFallback,
): ReadonlyArray<BotPetJobMotion> | null {
  if (job.kind !== "create-pet") return null;
  const order: ReadonlyArray<string> = job.states ?? BOT_PET_BASE_STATES;
  const drawn =
    job.status === "processing" || job.status === "ready" ? Infinity : job.progress.done;
  return BOT_PET_BASE_STATES.map((state) => {
    const index = order.indexOf(state);
    return {
      state,
      label: resolve(BASE_STATE_LABELS[state]),
      status:
        index < 0 || index < drawn
          ? "drawn"
          : index === drawn && job.status === "generating"
            ? "drawing"
            : "waiting",
    };
  });
}

/**
 * A custom pet's drawing in a few words for its tile in a pet picker: how far the drawing on its
 * way is, or how much is drawn after one stopped. Null for a whole pet.
 */
export function botPetTileProgress(
  pet: Pick<CustomBotPet, "id" | "missing">,
  jobs: ReadonlyArray<BotPetJob>,
  resolve: M = mFallback,
): string | null {
  const total = BOT_PET_BASE_STATES.length;
  const job = jobs.find(
    (candidate) =>
      candidate.kind === "create-pet" && candidate.petId === pet.id && isBotPetJobActive(candidate),
  );
  if (job?.status === "queued")
    return resolve(msg({ context: "a pet waiting to be drawn" })`Waiting`);
  if (job !== undefined) {
    const before = total - (job.states?.length ?? total);
    const current = before + Math.min(job.progress.done + 1, job.progress.total);
    return resolve(msg`Drawing ${{ current }} of ${{ total }}`);
  }
  const missing = pet.missing?.length ?? 0;
  return missing === 0 ? null : resolve(msg`${{ drawn: total - missing }} of ${{ total }} drawn`);
}

/** Whole minutes from `from` to `nowMs`, never negative. */
const minutesSince = (from: string, nowMs: number) =>
  Math.max(0, Math.floor((nowMs - Date.parse(from)) / MINUTE_MS));

/**
 * The image being drawn: how long it has taken against how long one usually takes. Null when its
 * start is unknown, as from a server that reports only when the whole job started.
 */
function imageTime(job: BotPetJob, nowMs: number, resolve: M) {
  const startedAt =
    job.currentImage?.startedAt ?? (job.kind === "learn-motion" ? job.startedAt : undefined);
  if (startedAt === undefined) return null;
  const minutes = minutesSince(startedAt, nowMs);
  const { min, max } = USUAL_IMAGE_MINUTES;
  if (minutes === 0) return resolve(msg`Just started, usually ${{ min }} to ${{ max }}m`);
  return minutes <= max
    ? resolve(msg`${{ minutes }}m of about ${{ min }} to ${{ max }}m`)
    : resolve(
        msg`${{ minutes }}m, longer than usual. It stops at ${{ limit: BOT_PET_IMAGE_TIMEOUT_MINUTES }}m.`,
      );
}

/**
 * Where a job is, in one or two short lines: its place in line, what is drawing and for how long,
 * or how long it took. `jobs` is the server's list, newest first; it draws one job at a time,
 * oldest first. `nowMs` is on the server's clock. A failure's reason is left to clients.
 */
export function botPetJobLines(
  job: BotPetJob,
  jobs: ReadonlyArray<BotPetJob>,
  nowMs: number,
  resolve: M = mFallback,
): ReadonlyArray<string> {
  switch (job.status) {
    case "queued": {
      const index = jobs.findIndex((other) => other.id === job.id);
      const count = jobs.slice(index + 1).filter(isBotPetJobActive).length;
      return [
        count <= 1
          ? resolve(msg({ context: "a waiting pet drawing" })`Next in line`)
          : resolve(
              msg`${plural(
                { count },
                {
                  one: part`${{ count }} drawing ahead in line`,
                  other: part`${{ count }} drawings ahead in line`,
                },
              )}`,
            ),
      ];
    }
    case "generating": {
      const time = imageTime(job, nowMs, resolve);
      const retry = (job.currentImage?.attempt ?? 1) > 1;
      const motion =
        botPetJobMotions(job, resolve)?.find((each) => each.status === "drawing")?.label ?? null;
      const drawing =
        motion === null
          ? retry
            ? resolve(msg`Drawing again after an uneven try`)
            : resolve(msg({ context: "a pet drawing in progress" })`Drawing`)
          : retry
            ? resolve(msg`Drawing ${{ motion }} again after an uneven try`)
            : resolve(msg`Drawing ${{ motion }}`);
      const current = time === null ? drawing : `${drawing} · ${time}`;
      if (job.kind === "learn-motion") return [current];
      const { done, total } = job.progress;
      return [resolve(msg`${{ done }} of ${{ total }} motions drawn`), current];
    }
    case "processing":
      return [resolve(msg`Putting the frames together and saving`)];
    case "ready": {
      if (job.startedAt === undefined) return [];
      const minutes = minutesSince(job.startedAt, Date.parse(job.updatedAt));
      return [
        minutes === 0
          ? resolve(msg`Done in under a minute`)
          : resolve(msg`Done in ${{ minutes }}m`),
      ];
    }
    case "failed": {
      if (job.kind === "learn-motion") return [];
      const { done, total } = job.progress;
      return [resolve(msg`Stopped at ${{ done }} of ${{ total }} motions drawn`)];
    }
  }
}

const DRAW_FAILURE_MESSAGES: Readonly<Record<BotPetDrawFailure, string | Msg>> = {
  timeout: msg`Codex took over ${{ minutes: BOT_PET_IMAGE_TIMEOUT_MINUTES }} minutes on one image.`,
  "no-image": msg`Codex finished without drawing an image.`,
  "usage-limit": msg`Codex hit its usage limit. Try again later.`,
  "signed-out": msg`Codex is signed out on this machine. Sign in and try again.`,
  "image-generation-off": msg`Image generation is off in Codex.`,
  "model-unsupported": msg`The Codex model on this machine can't draw images.`,
  network: msg`Codex couldn't reach its servers. Check the connection and try again.`,
  "codex-unavailable": msg`Codex couldn't start on this machine.`,
  "codex-error": msg`Codex reported an error.`,
};

/** Why Codex could not draw, when the server read it from the run. Null otherwise. */
export function botPetDrawFailureMessage(job: BotPetJob, resolve: M = mFallback): string | null {
  return job.drawFailure === undefined ? null : resolve(DRAW_FAILURE_MESSAGES[job.drawFailure]);
}

const EFFORT_LABELS: Readonly<Partial<Record<string, string | Msg>>> = {
  minimal: msg({ context: "reasoning effort" })`minimal effort`,
  low: msg({ context: "reasoning effort" })`low effort`,
  medium: msg({ context: "reasoning effort" })`medium effort`,
  high: msg({ context: "reasoning effort" })`high effort`,
  xhigh: msg({ context: "reasoning effort" })`extra high effort`,
};

/** What draws a job, such as "Codex · GPT-5 · low effort". */
export function botPetDrawnWithLabel(drawnWith: BotPetDrawnWith, resolve: M = mFallback): string {
  const effort = drawnWith.reasoningEffort;
  const effortLabel = effort === undefined ? undefined : EFFORT_LABELS[effort];
  return [
    drawnWith.provider,
    drawnWith.model ?? resolve(msg`Codex default model`),
    effort === undefined
      ? undefined
      : effortLabel === undefined
        ? resolve(msg({ context: "reasoning effort" })`${{ effort }} effort`)
        : resolve(effortLabel),
  ]
    .filter((part) => part !== undefined)
    .join(" · ");
}
