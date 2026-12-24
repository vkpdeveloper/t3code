import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_FINISHED_JOB_LISTED_MS,
  botPetJobsForPet,
  type BotPetJob,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useState } from "react";

import { appAtomRegistry } from "../../../rpc/atomRegistry";
import { botPetEnvironment } from "../../../state/botPets";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

export function useAllPetJobs(environmentId: EnvironmentId): ReadonlyArray<BotPetJob> {
  return AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} })),
    () => EMPTY_JOBS,
  );
}

export function usePetJob(environmentId: EnvironmentId, jobId: string | null): BotPetJob | null {
  const jobs = useAllPetJobs(environmentId);
  return jobId === null ? null : (jobs.find((job) => job.id === jobId) ?? null);
}

// The server keeps finished jobs; hiding one is this window's choice, so it lives here.
const dismissedPetJobsAtom = Atom.make<ReadonlyArray<string>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-pet-jobs-dismissed"),
);

export const dismissPetJob = (jobId: string) =>
  appAtomRegistry.set(dismissedPetJobsAtom, [...appAtomRegistry.get(dismissedPetJobsAtom), jobId]);

/** A bot's pet jobs from the server, whoever started them, minus the finished ones dismissed. */
export function useBotPetJobs(environmentId: EnvironmentId, petId: string) {
  const jobs = useAllPetJobs(environmentId);
  const dismissed = useAtomValue(dismissedPetJobsAtom);
  const [openedAt] = useState(() => Date.now());
  return botPetJobsForPet(jobs, petId, openedAt - BOT_PET_FINISHED_JOB_LISTED_MS).filter(
    (job) => !dismissed.includes(job.id),
  );
}
