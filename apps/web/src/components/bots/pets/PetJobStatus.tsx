import { useAtomValue } from "@effect/atom-react";
import {
  canRetryBotPetJob,
  isBotPetJobActive,
  isBotPetJobCancellable,
  leadBotPetJob,
  type BotPetJob,
  type EnvironmentId,
} from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react";
import { PawPrintIcon, RotateCcwIcon, XIcon } from "lucide-react";

import { cn } from "../../../lib/utils";
import { appAtomRegistry } from "../../../rpc/atomRegistry";
import { botPanelOpenAtom } from "../../../state/bots";
import { botPetEnvironment } from "../../../state/botPets";
import { useAtomCommand } from "../../../state/use-atom-command";
import { Button } from "../../ui/button";
import { petJobProgressMessage, petJobSummary } from "./petCopy";
import { PetJobMachine } from "./PetJobProgress";
import { dismissPetJob, useBotPetJobs } from "./usePetJobs";

interface PetJobTarget {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
}

/** Cancel while it waits or draws, try a failed motion again, dismiss once it is done. */
function PetJobActions({
  environmentId,
  job,
}: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const gt = useGT();
  const cancelJob = useAtomCommand(botPetEnvironment.cancelJob);
  const learnMotion = useAtomCommand(botPetEnvironment.learnMotion);
  const canCancel = useAtomValue(botPetEnvironment.cancelJob.permissionAtom(environmentId));
  const canLearn = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const retry = async () => {
    const result = await learnMotion({
      environmentId,
      input: { petId: job.petId, motion: job.label },
    });
    if (result._tag === "Success") dismissPetJob(job.id);
  };
  return (
    <span className="flex shrink-0 items-center">
      {canCancel && isBotPetJobCancellable(job) ? (
        <Button
          size="xs"
          variant="ghost-muted"
          onClick={() => void cancelJob({ environmentId, input: { jobId: job.id } })}
        >
          {gt({ context: "stop a pet drawing" })`Cancel`}
        </Button>
      ) : null}
      {canLearn && canRetryBotPetJob(job) ? (
        <Button
          size="icon-xs"
          variant="ghost-muted"
          aria-label={gt`Try again`}
          onClick={() => void retry()}
        >
          <RotateCcwIcon />
        </Button>
      ) : null}
      {isBotPetJobActive(job) ? null : (
        <Button
          size="icon-xs"
          variant="ghost-muted"
          aria-label={gt`Dismiss`}
          onClick={() => dismissPetJob(job.id)}
        >
          <XIcon />
        </Button>
      )}
    </span>
  );
}

/** One line in the bot's header for as long as its pet has a job; the panel lists them all. */
export function BotPetJobLine({ environmentId, petId }: PetJobTarget) {
  const gt = useGT();
  const m = useMessages();
  const jobs = useBotPetJobs(environmentId, petId);
  const lead = leadBotPetJob(jobs);
  if (lead === undefined) return null;
  const more = jobs.length - 1;
  return (
    <span className="flex min-w-0 items-center gap-0.5">
      <button
        type="button"
        onClick={() => appAtomRegistry.set(botPanelOpenAtom, true)}
        className={cn(
          "flex min-w-0 cursor-pointer items-center gap-1 rounded px-1 text-xs hover:bg-accent",
          lead.status === "failed" ? "text-destructive" : "text-muted-foreground",
        )}
      >
        <PawPrintIcon aria-hidden className="size-3 shrink-0" />
        <span className="truncate">{m(petJobSummary(lead))}</span>
        {more > 0 ? (
          <span className="shrink-0">
            {gt({ context: "more pet drawings besides the one shown" })`+${{ count: more }}`}
          </span>
        ) : null}
      </button>
      <PetJobActions environmentId={environmentId} job={lead} />
    </span>
  );
}

/** Every job the bot's pet has, with how far it got and why one failed. */
export function BotPetJobsSection({ environmentId, petId }: PetJobTarget) {
  const gt = useGT();
  const jobs = useBotPetJobs(environmentId, petId);
  if (jobs.length === 0) return null;
  return (
    <section aria-label={gt`Pet drawings`} className="px-2 pt-1 pb-3">
      <h3 className="flex h-8 items-center text-xs font-medium text-sidebar-muted-foreground">
        {gt`Pet drawings`}
      </h3>
      <ul className="space-y-2">
        {jobs.map((job) => (
          <PetJobRow key={job.id} environmentId={environmentId} job={job} />
        ))}
      </ul>
    </section>
  );
}

function PetJobRow({
  environmentId,
  job,
}: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const m = useMessages();
  const fraction =
    job.status === "ready"
      ? 1
      : job.progress.total === 0
        ? 0
        : job.progress.done / job.progress.total;
  return (
    <li className="text-xs">
      <div className="flex items-center gap-1">
        <span className="min-w-0 flex-1 truncate font-medium">{m(petJobSummary(job))}</span>
        <PetJobActions environmentId={environmentId} job={job} />
      </div>
      {isBotPetJobActive(job) ? (
        <div
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={job.progress.total}
          aria-valuenow={job.progress.done}
          className="mt-1 h-1 overflow-hidden rounded-full bg-muted"
        >
          <div className="h-full rounded-full bg-primary" style={{ width: `${fraction * 100}%` }} />
        </div>
      ) : null}
      <p
        role={job.status === "failed" ? "alert" : undefined}
        className={cn(
          "mt-1",
          job.status === "failed" ? "text-destructive" : "text-muted-foreground",
        )}
      >
        {m(petJobProgressMessage(job))}
      </p>
      <PetJobMachine environmentId={environmentId} job={job} />
    </li>
  );
}

/** A paw beside a bot in the sidebar while its pet is drawing, red if a drawing failed. */
export function BotPetJobMark({ environmentId, petId }: PetJobTarget) {
  const jobs = useBotPetJobs(environmentId, petId);
  const failed = jobs.some((job) => job.status === "failed");
  if (!failed && !jobs.some(isBotPetJobActive)) return null;
  return (
    <PawPrintIcon
      aria-hidden
      className={cn("size-3.5 shrink-0", failed ? "text-destructive" : "text-muted-foreground")}
    />
  );
}
