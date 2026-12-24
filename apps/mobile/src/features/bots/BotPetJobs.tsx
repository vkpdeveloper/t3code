import { useAtomValue } from "@effect/atom-react";
import {
  botPetDrawFailureMessage,
  botPetDrawnWithLabel,
  botPetJobLines,
  botPetJobMotions,
} from "@t3tools/client-runtime/botPetJobs";
import { toServerClock } from "@t3tools/client-runtime/clock";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_FINISHED_JOB_LISTED_MS,
  botPetJobsForPet,
  canRetryBotPetJob,
  isBotPetJobActive,
  isBotPetJobCancellable,
  type BotPetJob,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { useRelativeTime } from "../../components/RelativeTime";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import { cn } from "../../lib/cn";
import { useNowMinuteMs } from "../../lib/clock";
import { appAtomRegistry } from "../../state/atom-registry";
import { botPetEnvironment } from "../../state/bots";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";
import { useBotEnvironments } from "./botPresence";
import { petJobProgressMessage, petJobSummary } from "./petCopy";
import { useBotPetList } from "./petSprites";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

// The server keeps finished jobs; hiding one is this device's choice, so it lives here.
const dismissedPetJobsAtom = Atom.make<ReadonlyArray<string>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("mobile-bot-pet-jobs-dismissed"),
);

const dismissPetJob = (jobId: string) =>
  appAtomRegistry.set(dismissedPetJobsAtom, [...appAtomRegistry.get(dismissedPetJobsAtom), jobId]);

export function useAllPetJobs(environmentId: EnvironmentId) {
  return AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} })),
    () => EMPTY_JOBS,
  );
}

/** A bot's pet jobs from the server, whoever started them, minus the finished ones dismissed. */
export function useBotPetJobs(environmentId: EnvironmentId, petId: string) {
  const jobs = useAllPetJobs(environmentId);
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

/**
 * One segment per image: drawn ones filled, the one drawing half filled, so the bar moves as soon
 * as drawing starts. Never animates.
 */
export function PetDrawingBar(props: { readonly job: BotPetJob }) {
  const gt = useGT();
  const m = useMessages();
  const { job } = props;
  const segments = botPetJobMotions(job, m) ?? [
    {
      state: job.label,
      status:
        job.status === "ready" || job.status === "processing"
          ? "drawn"
          : job.status === "generating"
            ? "drawing"
            : "waiting",
    },
  ];
  return (
    <View
      accessible
      accessibilityRole="progressbar"
      accessibilityLabel={gt`Motions drawn`}
      accessibilityValue={{
        min: 0,
        max: segments.length,
        now: segments.filter((segment) => segment.status === "drawn").length,
      }}
      className="h-1.5 flex-row gap-0.5"
    >
      {segments.map((segment) => (
        <View
          key={segment.state}
          className={cn(
            "flex-1 rounded-full",
            segment.status === "drawn"
              ? "bg-primary"
              : segment.status === "drawing"
                ? "bg-primary/45"
                : "bg-foreground/10",
          )}
        />
      ))}
    </View>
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
  const drawMissing = useAtomCommand(botPetEnvironment.drawMissing, "bot pet retry");
  const list = useBotPetList(environmentId);
  const canCancel = useAtomValue(botPetEnvironment.cancelJob.permissionAtom(environmentId));
  const canLearn = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const allJobs = useAllPetJobs(environmentId);
  // Elapsed times count whole minutes, so the row updates once a minute at most.
  const nowMs = toServerClock(environmentId, useNowMinuteMs());
  const [detailOpen, setDetailOpen] = useState(false);
  const lines = botPetJobLines(job, allJobs, nowMs, m);
  const motions = job.status === "ready" ? null : botPetJobMotions(job, m);
  const failed = job.status === "failed";
  // A new pet draws only the motions it is missing.
  const retry = async () => {
    const result =
      job.kind === "create-pet"
        ? await drawMissing({ environmentId, input: { petId: job.petId } })
        : await learnMotion({ environmentId, input: { petId: job.petId, motion: job.label } });
    if (result._tag === "Success") dismissPetJob(job.id);
    else alertBotFailure(gt`Could not start drawing again`, result, m);
  };
  const cancel = async () => {
    const result = await cancelJob({ environmentId, input: { jobId: job.id } });
    alertBotFailure(gt`Could not stop drawing`, result, m);
  };
  return (
    <View className="gap-2">
      <Text className="font-t3-medium text-base text-foreground">{m(petJobSummary(job))}</Text>
      {failed ? (
        <Text className="text-sm text-danger-foreground">
          {botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job))}
        </Text>
      ) : null}
      {lines.map((line) => (
        <Text key={line} className="text-sm text-foreground-muted">
          {line}
        </Text>
      ))}
      {job.kind === "create-pet" && isBotPetJobActive(job) ? <PetDrawingBar job={job} /> : null}
      {motions === null ? null : (
        <View className="flex-row flex-wrap gap-1.5">
          {motions.map((motion) => (
            <Chip
              key={motion.state}
              size="small"
              label={motion.label}
              selected={motion.status === "drawing"}
              {...(motion.status === "drawn" ? { icon: "checkmark" as const } : {})}
            />
          ))}
        </View>
      )}
      {job.drawnWith === undefined ? null : (
        <Text className="text-xs text-foreground-muted" numberOfLines={1}>
          {botPetDrawnWithLabel(job.drawnWith, m)}
        </Text>
      )}
      {job.failureDetail === undefined ? null : (
        <View className="gap-1">
          <Pressable
            accessibilityRole="button"
            accessibilityState={{ expanded: detailOpen }}
            onPress={() => setDetailOpen(!detailOpen)}
          >
            <Text className="text-xs text-foreground-muted">
              {detailOpen
                ? gt({ context: "a failed drawing's error output" })`Hide details`
                : gt({ context: "a failed drawing's error output" })`Details`}
            </Text>
          </Pressable>
          {detailOpen ? (
            <Text selectable className="font-mono text-xs text-foreground-muted">
              {job.failureDetail}
            </Text>
          ) : null}
        </View>
      )}
      <View className="flex-row gap-2">
        {canCancel && isBotPetJobCancellable(job) ? (
          <Button
            label={gt({ context: "stop a pet drawing" })`Cancel`}
            size="compact"
            onPress={() => void cancel()}
          />
        ) : null}
        {canLearn && canRetryBotPetJob(job, list) ? (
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
