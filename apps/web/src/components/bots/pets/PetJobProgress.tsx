import { botPetDrawFailureMessage, botPetJobMotions } from "@t3tools/client-runtime/botPetJobs";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotPetJob } from "@t3tools/contracts/botPets";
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

/**
 * One segment per image: drawn ones filled, the one drawing half filled, so the bar moves as soon
 * as drawing starts. Never animates.
 */
export function PetDrawingBar({
  job,
  className,
}: {
  readonly job: BotPetJob;
  readonly className?: string;
}) {
  const gt = useGT();
  const m = useMessages();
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
    <div
      role="progressbar"
      aria-label={gt`Motions drawn`}
      aria-valuemin={0}
      aria-valuemax={segments.length}
      aria-valuenow={segments.filter((segment) => segment.status === "drawn").length}
      className={cn("flex h-1.5 gap-0.5", className)}
    >
      {segments.map((segment) => (
        <span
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
    </div>
  );
}

/** The bar and a line of text; no looping animation. */
export function PetJobProgress({
  environmentId,
  job,
}: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const m = useMessages();
  return (
    <div className="flex flex-col gap-2">
      {job.status === "failed" ? null : <PetDrawingBar job={job} />}
      <p
        role={job.status === "failed" ? "alert" : "status"}
        className={
          job.status === "failed" ? "text-sm text-destructive" : "text-sm text-muted-foreground"
        }
      >
        {botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job))}
      </p>
      <PetJobMachine environmentId={environmentId} job={job} className="text-xs" />
    </div>
  );
}
