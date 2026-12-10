import type {
  BotPetDrawingAvailability,
  BotPetJob,
  BotPetJobFailure,
  BotPetSpecies,
} from "@t3tools/contracts";
import { BOT_PET_IMAGE_TIMEOUT_MINUTES, BOT_PET_MAX_LEARNED_STATES } from "@t3tools/contracts";
import { msg, type Msg } from "gt-react";

export const PET_SPECIES_LABELS: Readonly<Record<BotPetSpecies, string | Msg>> = {
  cat: msg("Cat"),
  dog: msg("Dog"),
  "guinea-pig": msg("Guinea pig"),
  rabbit: msg("Rabbit"),
  hamster: msg("Hamster"),
  mouse: msg("Mouse"),
  parrot: msg("Parrot"),
  goldfish: msg("Goldfish"),
  other: msg({ context: "species of pet" })`Other`,
};

export const PET_FAILURE_MESSAGES: Readonly<Record<BotPetJobFailure, string | Msg>> = {
  "image-generation-unavailable": msg("Custom pets need Codex with image generation turned on."),
  "image-generation-failed": msg("Codex could not draw the pet. Try again."),
  "invalid-art": msg("The drawing came out uneven. Try again."),
  "learned-state-limit": msg`A pet can learn at most ${{ count: BOT_PET_MAX_LEARNED_STATES }} motions. Remove one to teach another.`,
  "pet-not-found": msg("This pet is no longer here."),
  storage: msg("The pet files could not be saved."),
  interrupted: msg("The server stopped before the drawing was finished."),
};

const RPC_FAILURES: Readonly<Record<string, BotPetJobFailure>> = {
  ImageGenerationUnavailableError: "image-generation-unavailable",
  BotPetLearnedStateLimitError: "learned-state-limit",
  BotPetNotFoundError: "pet-not-found",
  BotPetStorageError: "storage",
};

/** The message for a request the server refused before it queued a job. */
export const petRequestFailureMessage = (error: unknown): string | Msg => {
  if (typeof error !== "object" || error === null) return msg("Something went wrong. Try again.");
  const tag = "_tag" in error ? String(error._tag) : "";
  if (tag === "BotPetPhotoNotFoundError") return msg("The photo upload expired. Choose it again.");
  const botNames: unknown =
    tag === "BotPetInUseError" && "botNames" in error ? error.botNames : null;
  if (Array.isArray(botNames)) {
    const names = botNames.filter((name): name is string => typeof name === "string").join(", ");
    return msg`${{ names }} still use this pet. Give them another pet first.`;
  }
  const failure = RPC_FAILURES[tag];
  return failure === undefined
    ? msg("Something went wrong. Try again.")
    : PET_FAILURE_MESSAGES[failure];
};

export const petJobProgressMessage = (job: BotPetJob): string | Msg => {
  switch (job.status) {
    case "queued":
      return msg("Waiting for another drawing to finish.");
    case "generating":
      return job.progress.total === 1
        ? msg("Drawing. This can take a few minutes.")
        : msg`Drawing ${{ done: Math.min(job.progress.done + 1, job.progress.total) }} of ${{ total: job.progress.total }}. Each one can take a few minutes.`;
    case "processing":
      return msg("Finishing up.");
    case "ready":
      return msg("Ready.");
    case "failed":
      return job.timedOut === true
        ? msg`Codex took over ${{ minutes: BOT_PET_IMAGE_TIMEOUT_MINUTES }} minutes on one drawing. Try again.`
        : PET_FAILURE_MESSAGES[job.failure ?? "storage"];
  }
};

/** A job in a few words, with the motion or pet it is for. */
export const petJobSummary = (job: BotPetJob): string | Msg => {
  const motion = job.label;
  const name = job.label;
  if (job.kind === "learn-motion") {
    switch (job.status) {
      case "queued":
        return msg`Waiting to learn ${{ motion }}`;
      case "generating":
      case "processing":
        return msg`Learning ${{ motion }}`;
      case "ready":
        return msg`Learned ${{ motion }}`;
      case "failed":
        return msg`Could not learn ${{ motion }}`;
    }
  }
  switch (job.status) {
    case "queued":
      return msg`Waiting to draw ${{ name }}`;
    case "generating":
    case "processing":
      return msg`Drawing ${{ name }}`;
    case "ready":
      return msg`${{ name }} is ready`;
    case "failed":
      return msg`Could not draw ${{ name }}`;
  }
};

/** Why a machine cannot draw pets, beside its name in the machine picker. */
export const PET_DRAWING_UNAVAILABLE: Readonly<
  Record<Exclude<BotPetDrawingAvailability, "available">, string | Msg>
> = {
  "no-codex": msg("Needs Codex"),
  "signed-out": msg("Codex is signed out"),
  "image-generation-off": msg("Image generation is off in Codex"),
};
