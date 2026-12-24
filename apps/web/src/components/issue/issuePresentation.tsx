import type { IssueState, IssueTrackerKind, IssuePriority } from "@t3tools/contracts/issue";
import { sourceControlClients } from "@t3tools/client-runtime/source-control-clients";
import { useGT } from "gt-react";
import {
  CircleCheckIcon,
  CircleDotIcon,
  CircleSlashIcon,
  TicketIcon,
  CircleAlertIcon,
  SignalHighIcon,
  SignalLowIcon,
  SignalMediumIcon,
} from "~/lib/icons";
import { cn } from "~/lib/utils";
import { JiraIcon, LinearIcon, type Icon, PlaneIcon } from "~/components/Icons";
import { getSourceControlPresentationForKind } from "~/sourceControlPresentation";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";
import { PULL_REQUEST_STATE_PRESENTATION } from "../pullRequest/pullRequestIcons";

export const IssueGlyph = { issue: CircleDotIcon } as const;

/** Name and mark per standalone tracker kind; one missing here falls back to its kind and a ticket. */
const STANDALONE_TRACKERS: Partial<Record<string, { providerName: string; Icon: Icon }>> = {
  linear: { providerName: "Linear", Icon: LinearIcon },
  jira: { providerName: "Jira", Icon: JiraIcon },
  plane: { providerName: "Plane", Icon: PlaneIcon },
};

/** A git host's tracker wears the host's own icon and name; a standalone tracker wears its kind. */
export function issueTrackerPresentation(tracker: IssueTrackerKind | string) {
  if (sourceControlClients.find(tracker) !== undefined) {
    return getSourceControlPresentationForKind(tracker);
  }
  return STANDALONE_TRACKERS[tracker] ?? { providerName: tracker, Icon: TicketIcon };
}

/**
 * Open and completed borrow the ink the pull-request states use for open and merged, so green
 * and violet mean the same thing on both pages; closed any other way than completed wears a
 * draft's grey, because work that stopped must not look like work that finished. The tracker's own state name is the label,
 * so a workflow tracker's "In Review" reads as itself.
 */
export function issueStatePresentation(state: IssueState) {
  if (state.category === "open") {
    return {
      ...PULL_REQUEST_STATE_PRESENTATION.open,
      label: state.name,
      Icon: CircleDotIcon,
    };
  }
  if (state.closeReason !== undefined && state.closeReason !== "completed") {
    return {
      ...PULL_REQUEST_STATE_PRESENTATION.draft,
      label: state.name,
      Icon: CircleSlashIcon,
    };
  }
  return {
    ...PULL_REQUEST_STATE_PRESENTATION.merged,
    label: state.name,
    Icon: CircleCheckIcon,
  };
}

export function IssueStateGlyph({ state, className }: { state: IssueState; className?: string }) {
  const presentation = issueStatePresentation(state);
  return (
    <Tooltip>
      {/* The list row is itself a button, so the trigger stays a span. */}
      <TooltipTrigger render={<span className="inline-flex shrink-0" />}>
        <presentation.Icon
          role="img"
          aria-label={presentation.label}
          className={cn("size-4 shrink-0", presentation.toneClassName, className)}
        />
      </TooltipTrigger>
      <TooltipPopup>{presentation.label}</TooltipPopup>
    </Tooltip>
  );
}

const PRIORITY_ICONS = {
  urgent: { Icon: CircleAlertIcon, toneClassName: "text-destructive" },
  high: { Icon: SignalHighIcon, toneClassName: "text-warning" },
  medium: { Icon: SignalMediumIcon, toneClassName: "text-muted-foreground" },
  low: { Icon: SignalLowIcon, toneClassName: "text-muted-foreground" },
} as const;

export function IssuePriorityLabel({
  priority,
  className,
}: {
  priority: IssuePriority;
  className?: string;
}) {
  const gt = useGT();
  const { Icon, toneClassName } = PRIORITY_ICONS[priority];
  const label = {
    urgent: gt({ context: "issue priority" })`Urgent`,
    high: gt({ context: "issue priority" })`High`,
    medium: gt({ context: "issue priority" })`Medium`,
    low: gt({ context: "issue priority" })`Low`,
  }[priority];
  return (
    <span className={cn("inline-flex shrink-0 items-center gap-1", className)}>
      <Icon aria-hidden className={cn("size-3.5 shrink-0", toneClassName)} />
      {label}
    </span>
  );
}

// Calendar days carry no time zone, so they are read and shown as UTC to keep the same day.
const DAY_FORMAT = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const DAY_WITH_YEAR_FORMAT = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});

/**
 * `Dec 2 - Dec 3`, with years when the ends fall in different ones, either end alone, or null
 * when the issue is not planned on a calendar.
 */
export function issueDayRange(start: string | undefined, due: string | undefined) {
  const day = (value: string | undefined) => {
    const time = value === undefined ? Number.NaN : Date.parse(`${value.slice(0, 10)}T00:00:00Z`);
    return Number.isNaN(time) ? null : new Date(time);
  };
  const from = day(start);
  const to = day(due);
  if (from !== null && to !== null) {
    if (from.getTime() === to.getTime()) return DAY_FORMAT.format(to);
    const format =
      from.getUTCFullYear() === to.getUTCFullYear() ? DAY_FORMAT : DAY_WITH_YEAR_FORMAT;
    return `${format.format(from)} - ${format.format(to)}`;
  }
  const only = to ?? from;
  return only === null ? null : DAY_FORMAT.format(only);
}
