import type { BotPetJob } from "@t3tools/contracts";
import { useMessages } from "gt-react";

import { petJobProgressMessage } from "./petCopy";

/** A determinate bar and a line of text; no looping animation. */
export function PetJobProgress({ job }: { readonly job: BotPetJob }) {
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
    </div>
  );
}
