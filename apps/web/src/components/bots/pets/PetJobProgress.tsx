import type { BotPetJob, EnvironmentId } from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react";

import { useRelativeTimeState } from "../../../hooks/useRelativeTimeState";
import { cn } from "../../../lib/utils";
import { useEnvironmentPresentation } from "../../../state/presentation";
import { petJobProgressMessage } from "./petCopy";

/** The machine drawing a job and, while it draws, when it began. Null until the name is known. */
export function PetJobMachine({
  environmentId,
  job,
  className,
}: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
  readonly className?: string;
}) {
  const gt = useGT();
  const machine = useEnvironmentPresentation(environmentId).presentation?.entry.target.label;
  const drawing = job.status === "generating" || job.status === "processing";
  const started = useRelativeTimeState(drawing ? (job.startedAt ?? null) : null);
  if (machine === undefined) return null;
  return (
    <p className={cn("truncate text-muted-foreground", className)}>
      {started.status === "relative"
        ? gt`${{ machine }} · started ${{ time: started.label }}`
        : machine}
    </p>
  );
}

/** A determinate bar and a line of text; no looping animation. */
export function PetJobProgress({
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
    <div className="flex flex-col gap-2">
      {job.status === "failed" ? null : (
        <div
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={job.progress.total}
          aria-valuenow={job.progress.done}
          className="h-1.5 overflow-hidden rounded-full bg-muted"
        >
          <div className="h-full rounded-full bg-primary" style={{ width: `${fraction * 100}%` }} />
        </div>
      )}
      <p
        role={job.status === "failed" ? "alert" : "status"}
        className={
          job.status === "failed" ? "text-sm text-destructive" : "text-sm text-muted-foreground"
        }
      >
        {m(petJobProgressMessage(job))}
      </p>
      <PetJobMachine environmentId={environmentId} job={job} className="text-xs" />
    </div>
  );
}
