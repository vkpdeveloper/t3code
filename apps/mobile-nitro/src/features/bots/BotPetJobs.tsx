import type { BotPetJob, EnvironmentId } from "@t3tools/contracts";

const NO_JOBS: ReadonlyArray<BotPetJob> = [];

/** A bot's pet jobs from the server, whoever started them, minus the finished ones dismissed. */
export function useBotPetJobs(_environmentId: EnvironmentId, _petId: string) {
  return NO_JOBS;
}

export function BotPetJobs(_props: {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
}) {
  return null;
}
