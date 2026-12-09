import { useAtomValue } from "@effect/atom-react";
import {
  BOT_PET_BASE_STATES,
  locateBotPetState,
  type BotPetId,
  type BotPetJob,
  type EnvironmentId,
} from "@t3tools/contracts";
import { AsyncResult } from "effect/reactivity";

import { botPetEnvironment } from "../../../state/botPets";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

export function usePetJob(environmentId: EnvironmentId, jobId: string | null): BotPetJob | null {
  const jobs = AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} })),
    () => EMPTY_JOBS,
  );
  return jobId === null ? null : (jobs.find((job) => job.id === jobId) ?? null);
}

/** Where a pet's own sheet keeps `stateId`: a custom pet's sheet, or a built-in pet's overlay. */
export function usePetOwnSheet(environmentId: EnvironmentId, petId: BotPetId) {
  const list = AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.list({ environmentId, input: {} })),
    () => null,
  );
  const custom = list?.custom.find((pet) => pet.id === petId);
  const overlay = list?.overlays.find((entry) => entry.petId === petId);
  const own = custom ?? overlay;
  return {
    loaded: list !== null,
    custom,
    sheet: own?.sheet ?? null,
    /** Motions this pet learned, which it can forget. */
    learned: custom ? custom.states.slice(BOT_PET_BASE_STATES.length) : (overlay?.states ?? []),
    locate: (stateId: string) =>
      own === undefined ? null : locateBotPetState({ states: own.states }, undefined, stateId),
  };
}
