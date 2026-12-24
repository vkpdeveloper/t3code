import { BOT_PET_WS_METHODS, type BotPetJob } from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Effect from "effect/Effect";

import type { EnvironmentRegistry } from "../connection/registry.ts";
import {
  createEnvironmentRpcCommand,
  createEnvironmentRpcQueryAtomFamily,
  createEnvironmentRpcSubscriptionAtomFamily,
} from "./runtime.ts";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

export function createBotPetEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  const jobs = createEnvironmentRpcSubscriptionAtomFamily(runtime, {
    label: "environment-data:bot-pets:jobs",
    tag: BOT_PET_WS_METHODS.subscribeJobs,
  });
  const list = createEnvironmentRpcQueryAtomFamily(runtime, {
    label: "environment-data:bot-pets:list",
    tag: BOT_PET_WS_METHODS.list,
    // A finished job changes the pets, and so does each image a new pet's drawing commits.
    refreshTrigger: ({ environmentId }) => {
      const source = jobs({ environmentId, input: {} });
      return Atom.make((get) =>
        AsyncResult.getOrElse(get(source), () => EMPTY_JOBS)
          .flatMap((job) =>
            job.kind === "create-pet"
              ? [`${job.id}:${job.progress.done}`]
              : job.status === "ready"
                ? [job.id]
                : [],
          )
          .join(),
      );
    },
  });
  // Asked when the add-pet flow opens; a Codex setting may have changed since.
  const drawingAvailability = createEnvironmentRpcQueryAtomFamily(runtime, {
    label: "environment-data:bot-pets:drawing-availability",
    tag: BOT_PET_WS_METHODS.drawingAvailability,
    idleTtlMs: 0,
  });
  return {
    jobs,
    list,
    drawingAvailability,
    // The new pet is listed before any of it is drawn, so a bot can pick it at once.
    create: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:create",
      tag: BOT_PET_WS_METHODS.create,
      onSuccess: (target, registry) =>
        Effect.sync(() =>
          registry.refresh(list({ environmentId: target.environmentId, input: {} })),
        ),
    }),
    drawMissing: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:draw-missing",
      tag: BOT_PET_WS_METHODS.drawMissing,
    }),
    learnMotion: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:learn-motion",
      tag: BOT_PET_WS_METHODS.learnMotion,
    }),
    cancelJob: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:cancel-job",
      tag: BOT_PET_WS_METHODS.cancelJob,
    }),
    forgetMotion: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:forget-motion",
      tag: BOT_PET_WS_METHODS.forgetMotion,
      onSuccess: (target, registry) =>
        Effect.sync(() =>
          registry.refresh(list({ environmentId: target.environmentId, input: {} })),
        ),
    }),
    delete: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-pets:delete",
      tag: BOT_PET_WS_METHODS.delete,
      onSuccess: (target, registry) =>
        Effect.sync(() =>
          registry.refresh(list({ environmentId: target.environmentId, input: {} })),
        ),
    }),
  };
}
