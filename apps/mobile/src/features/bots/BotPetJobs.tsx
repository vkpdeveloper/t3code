import { useAtomValue } from "@effect/atom-react";
import {
  BOT_PET_FINISHED_JOB_LISTED_MS,
  botPetJobsForPet,
  canRetryBotPetJob,
  isBotPetJobActive,
  isBotPetJobCancellable,
  type BotPetJob,
  type EnvironmentId,
} from "@t3tools/contracts";
import { AsyncResult, Atom } from "effect/reactivity";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { View } from "react-native";

import { useRelativeTime } from "../../components/RelativeTime";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Progress } from "../../components/ui/Progress";
import { appAtomRegistry } from "../../state/atom-registry";
import { botPetEnvironment } from "../../state/bots";
import { useAtomCommand } from "../../state/use-atom-command";
import { useBotEnvironments } from "./botPresence";
import { petJobProgressMessage, petJobSummary } from "./petCopy";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

// The server keeps finished jobs; hiding one is this device's choice, so it lives here.
const dismissedPetJobsAtom = Atom.make<ReadonlyArray<string>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("mobile-bot-pet-jobs-dismissed"),
);

const dismissPetJob = (jobId: string) =>
  appAtomRegistry.set(dismissedPetJobsAtom, [...appAtomRegistry.get(dismissedPetJobsAtom), jobId]);

/** A bot's pet jobs from the server, whoever started them, minus the finished ones dismissed. */
export function useBotPetJobs(environmentId: EnvironmentId, petId: string) {
  const jobs = AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} })),
    () => EMPTY_JOBS,
  );
  const dismissed = useAtomValue(dismissedPetJobsAtom);
  const [openedAt] = useState(() => Date.now());
  return botPetJobsForPet(jobs, petId, openedAt - BOT_PET_FINISHED_JOB_LISTED_MS).filter(
    (job) => !dismissed.includes(job.id),
  );
}

function DrawingFor(props: { readonly machine: string; readonly startedAt: string }) {
  const gt = useGT();
  const time = useRelativeTime(props.startedAt);
  return gt`${{ machine: props.machine }} · drawing for ${{ time }}`;
}

/** The machine drawing a job and, while it draws, for how long. Null until the name is known. */
export function PetJobMachine(props: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const machine = useBotEnvironments().find(
    (candidate) => candidate.environmentId === props.environmentId,
  )?.label;
  const { job } = props;
  if (machine === undefined) return null;
  const drawing = job.status === "generating" || job.status === "processing";
  return (
    <Text className="text-xs text-foreground-muted" numberOfLines={1}>
      {drawing && job.startedAt !== undefined ? (
        <DrawingFor machine={machine} startedAt={job.startedAt} />
      ) : (
        machine
      )}
    </Text>
  );
}

/** Every job the bot's pet has, with how far it got, and a way to stop, retry or dismiss it. */
export function BotPetJobs(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
}) {
  const jobs = useBotPetJobs(props.environmentId, props.petId);
  if (jobs.length === 0) return null;
  return (
    <View className="gap-4 rounded-3xl bg-grouped-card px-4 py-4">
      {jobs.map((job) => (
        <PetJobRow key={job.id} environmentId={props.environmentId} job={job} />
      ))}
    </View>
  );
}

function PetJobRow(props: { readonly environmentId: EnvironmentId; readonly job: BotPetJob }) {
  const gt = useGT();
  const m = useMessages();
  const { environmentId, job } = props;
  const cancelJob = useAtomCommand(botPetEnvironment.cancelJob, "bot pet cancel");
  const learnMotion = useAtomCommand(botPetEnvironment.learnMotion, "bot pet retry");
  const canCancel = useAtomValue(botPetEnvironment.cancelJob.permissionAtom(environmentId));
  const canLearn = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const fraction = job.progress.total === 0 ? 0 : job.progress.done / job.progress.total;
  const retry = async () => {
    const result = await learnMotion({
      environmentId,
      input: { petId: job.petId, motion: job.label },
    });
    if (result._tag === "Success") dismissPetJob(job.id);
  };
  return (
    <View className="gap-2">
      <Text className="font-t3-medium text-base text-foreground">{m(petJobSummary(job))}</Text>
      <Text
        className={
          job.status === "failed"
            ? "text-sm text-danger-foreground"
            : "text-sm text-foreground-muted"
        }
      >
        {m(petJobProgressMessage(job))}
      </Text>
      <PetJobMachine environmentId={environmentId} job={job} />
      {isBotPetJobActive(job) ? <Progress value={fraction} /> : null}
      <View className="flex-row gap-2">
        {canCancel && isBotPetJobCancellable(job) ? (
          <Button
            label={gt({ context: "stop a pet drawing" })`Cancel`}
            size="compact"
            onPress={() => void cancelJob({ environmentId, input: { jobId: job.id } })}
          />
        ) : null}
        {canLearn && canRetryBotPetJob(job) ? (
          <Button label={gt`Try again`} size="compact" onPress={() => void retry()} />
        ) : null}
        {isBotPetJobActive(job) ? null : (
          <Button
            label={gt`Dismiss`}
            tone="text"
            size="compact"
            onPress={() => dismissPetJob(job.id)}
          />
        )}
      </View>
    </View>
  );
}
