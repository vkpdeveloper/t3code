import { useAtomValue } from "@effect/atom-react";
import type { BotPetJob, EnvironmentId } from "@t3tools/contracts";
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
