import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  canRetryBotPetJob,
  isBotPetJobActive,
  isBotPetJobCancellable,
  leadBotPetJob,
  type BotPetJob,
} from "@t3tools/contracts/botPets";
import {
  botPetDrawFailureMessage,
  botPetDrawnWithLabel,
  botPetJobLines,
  botPetJobMotions,
} from "@t3tools/client-runtime/botPetJobs";
import { toServerClock } from "@t3tools/client-runtime/clock";
import { useGT, useMessages } from "gt-react";
import type { ReactElement } from "react";
import { CheckIcon, ChevronRightIcon, PawPrintIcon, RotateCcwIcon, XIcon } from "~/lib/icons";

import { useNowMinute } from "../../../hooks/useNowMinute";
import { cn } from "../../../lib/utils";
import { botPetEnvironment } from "../../../state/botPets";
import { useAtomCommand } from "../../../state/use-atom-command";
import { ThreadDetailsSection } from "../../chat/ThreadDetailsSection";
import { THREAD_DETAILS_PANEL_ICON_CLASS } from "../../chat/threadDetailsPanelStyles";
import { Button } from "../../ui/button";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "../../ui/collapsible";
import { SharedTooltipTrigger } from "../../ui/shared-tooltip";
import { useBotPetList } from "../petRegistry";
import { petJobProgressMessage, petJobSummary } from "./petCopy";
import { PetDrawingBar } from "./PetJobProgress";
import { dismissPetJob, useAllPetJobs, useBotPetJobs } from "./usePetJobs";

interface PetJobTarget {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
}

/**
 * Cancel while it waits or draws, try a failed one again (a new pet draws only what it is
 * missing), dismiss once it is done.
 */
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
  const drawMissing = useAtomCommand(botPetEnvironment.drawMissing);
  const canCancel = useAtomValue(botPetEnvironment.cancelJob.permissionAtom(environmentId));
  const canLearn = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const list = useBotPetList(environmentId);
  const retry = async () => {
    const result =
      job.kind === "create-pet"
        ? await drawMissing({ environmentId, input: { petId: job.petId } })
        : await learnMotion({ environmentId, input: { petId: job.petId, motion: job.label } });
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
      {canLearn && canRetryBotPetJob(job, list) ? (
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

/** Why a failed job failed, in the most specific words the server gave. */
function usePetJobFailure(job: BotPetJob) {
  const m = useMessages();
  return botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job));
}

/**
 * One line in the bot's header for as long as its pet has a job; the thread details card lists
 * them all, so the line opens it.
 */
export function BotPetJobLine({
  environmentId,
  petId,
  onOpenDetails,
}: PetJobTarget & { readonly onOpenDetails: () => void }) {
  const gt = useGT();
  const m = useMessages();
  const jobs = useBotPetJobs(environmentId, petId);
  const lead = leadBotPetJob(jobs);
  if (lead === undefined) return null;
  const more = jobs.length - 1;
  const button = (
    <button
      type="button"
      onClick={onOpenDetails}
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
  );
  return (
    <span className="flex min-w-0 items-center gap-0.5">
      {lead.status === "failed" ? (
        <PetJobFailureTooltip job={lead}>{button}</PetJobFailureTooltip>
      ) : (
        button
      )}
      <PetJobActions environmentId={environmentId} job={lead} />
    </span>
  );
}

function PetJobFailureTooltip({
  job,
  children,
}: {
  readonly job: BotPetJob;
  readonly children: ReactElement;
}) {
  const failure = usePetJobFailure(job);
  return (
    <SharedTooltipTrigger
      render={children}
      label={
        <span className="flex max-w-72 flex-col gap-1">
          <span>{failure}</span>
          {job.failureDetail === undefined ? null : (
            <span className="line-clamp-3 font-mono text-muted-foreground">
              {job.failureDetail}
            </span>
          )}
        </span>
      }
      side="bottom"
    />
  );
}

/** The thread details card's list of every job the bot's pet has. Hidden while there are none. */
export function ThreadDetailsPetDrawings({ environmentId, petId }: PetJobTarget) {
  const gt = useGT();
  const jobs = useBotPetJobs(environmentId, petId);
  if (jobs.length === 0) return null;
  return (
    <ThreadDetailsSection headingId="thread-details-pet-drawings-heading" title={gt`Pet drawings`}>
      <ul className="m-0 flex list-none flex-col gap-1 p-0">
        {jobs.map((job) => (
          <PetJobRow key={job.id} environmentId={environmentId} job={job} />
        ))}
      </ul>
    </ThreadDetailsSection>
  );
}

function PetJobRow({
  environmentId,
  job,
}: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const gt = useGT();
  const m = useMessages();
  const allJobs = useAllPetJobs(environmentId);
  // Elapsed times count whole minutes, so the row updates once a minute at most.
  const minute = useNowMinute();
  const nowMs = toServerClock(environmentId, Date.parse(`${minute}:00Z`));
  const failure = usePetJobFailure(job);
  const lines = botPetJobLines(job, allJobs, nowMs, m);
  const motions = job.status === "ready" ? null : botPetJobMotions(job, m);
  const failed = job.status === "failed";
  return (
    <li className="flex flex-col gap-1 rounded-lg px-2.5 py-1.5">
      <div className="flex min-h-6 items-center gap-2.5">
        <PawPrintIcon
          aria-hidden
          className={cn(THREAD_DETAILS_PANEL_ICON_CLASS, failed && "text-destructive")}
        />
        <span className="min-w-0 flex-1 truncate text-sm font-medium text-foreground/80">
          {m(petJobSummary(job))}
        </span>
        <PetJobActions environmentId={environmentId} job={job} />
      </div>
      <div className="flex flex-col gap-1 ps-6.5 text-xs text-muted-foreground">
        {job.kind === "create-pet" && isBotPetJobActive(job) ? <PetDrawingBar job={job} /> : null}
        {failed ? (
          <p role="alert" className="text-destructive">
            {failure}
          </p>
        ) : null}
        {lines.map((line) => (
          <p key={line}>{line}</p>
        ))}
        {motions === null ? null : (
          <ul aria-label={gt`Motions`} className="m-0 flex list-none flex-wrap gap-1 p-0">
            {motions.map((motion) => (
              <li
                key={motion.state}
                className={cn(
                  "flex items-center gap-0.5 rounded-md px-1.5 py-0.5",
                  motion.status === "drawing"
                    ? "bg-primary/12 text-foreground"
                    : motion.status === "drawn"
                      ? "bg-muted text-foreground/80"
                      : "bg-muted/50 text-muted-foreground/70",
                )}
              >
                {motion.status === "drawn" ? (
                  <CheckIcon aria-label={gt`Drawn`} className="size-3" />
                ) : null}
                {motion.label}
              </li>
            ))}
          </ul>
        )}
        {job.drawnWith === undefined ? null : (
          <p className="truncate">{botPetDrawnWithLabel(job.drawnWith, m)}</p>
        )}
        {job.failureDetail === undefined ? null : (
          <Collapsible>
            <CollapsibleTrigger className="group flex items-center gap-0.5 rounded-sm outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring">
              <ChevronRightIcon aria-hidden className="size-3 group-data-[panel-open]:rotate-90" />
              {gt({ context: "a failed drawing's error output" })`Details`}
            </CollapsibleTrigger>
            <CollapsiblePanel animate={false}>
              <pre className="mt-1 max-h-40 overflow-auto rounded-md bg-muted p-2 font-mono text-2xs whitespace-pre-wrap break-words text-foreground/80">
                {job.failureDetail}
              </pre>
            </CollapsiblePanel>
          </Collapsible>
        )}
      </div>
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
