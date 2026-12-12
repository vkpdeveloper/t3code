import type { EnvironmentId } from "@t3tools/contracts";
import { useGT } from "gt-react";
import { memo } from "react";

import {
  BrainIcon,
  FileSearchIcon,
  GlobeIcon,
  HourglassIcon,
  PenLineIcon,
  TerminalIcon,
} from "~/lib/icons";
import { tickTextContent } from "~/lib/tickTextContent";
import type { TimelineEntry } from "../../session-logic";
import { formatWorkingTimerNow } from "./TimelineWorkGroupRows.logic";

type ComposerStatusPhase = "editing" | "running" | "reading" | "searching" | "thinking" | "working";

/** What the agent is doing right now, read off the newest timeline entry. */
export function composerStatusPhase(entry: TimelineEntry | undefined): ComposerStatusPhase {
  if (entry?.kind !== "work") return "working";
  const work = entry.entry;
  if (work.itemType === "file_change" || (work.changedFiles?.length ?? 0) > 0) return "editing";
  if (work.itemType === "command_execution" || work.command !== undefined) return "running";
  if (work.itemType === "file_search") return "reading";
  if (work.itemType === "web_search") return "searching";
  if (work.itemType === "reasoning" || work.tone === "thinking") return "thinking";
  return "working";
}

const PHASE_ICON = {
  editing: PenLineIcon,
  running: TerminalIcon,
  reading: FileSearchIcon,
  searching: GlobeIcon,
  thinking: BrainIcon,
  working: HourglassIcon,
} as const;

/**
 * The live status above the composer: what the agent is doing and for how long. The label
 * fades in once when the phase changes; the timer rewrites its own text, so nothing here
 * animates or re-renders while the agent works.
 */
export const ComposerStatusPill = memo(function ComposerStatusPill({
  phase,
  startedAt,
  environmentId,
}: {
  readonly phase: ComposerStatusPhase;
  readonly startedAt: string | null;
  readonly environmentId: EnvironmentId;
}) {
  const gt = useGT();
  const Icon = PHASE_ICON[phase];
  const label =
    phase === "editing"
      ? gt({ context: "what a session a bot started is doing" })`Editing files`
      : phase === "running"
        ? gt({ context: "what a session a bot started is doing" })`Running a command`
        : phase === "reading"
          ? gt({ context: "what a session a bot started is doing" })`Reading files`
          : phase === "searching"
            ? gt({ context: "what a session a bot started is doing" })`Browsing`
            : phase === "thinking"
              ? gt({ context: "what a session a bot started is doing" })`Thinking`
              : gt({ context: "what a session a bot started is doing" })`Working`;
  return (
    <div className="mb-2 flex">
      <div
        role="status"
        data-composer-status-pill={phase}
        className="pointer-events-auto inline-flex h-7 min-w-0 items-center gap-1.5 rounded-full border border-hairline bg-card px-2.5 text-foreground/90 text-xs"
      >
        <Icon className="size-3.5 shrink-0 text-muted-foreground" />
        <span key={phase} className="min-w-0 animate-fade-in truncate">
          {label}
        </span>
        {startedAt ? (
          <>
            <span aria-hidden className="text-muted-foreground/50">
              ·
            </span>
            <span
              aria-hidden
              ref={tickTextContent(() => formatWorkingTimerNow(startedAt, environmentId), true)}
              className="text-muted-foreground tabular-nums"
            />
          </>
        ) : null}
      </div>
    </div>
  );
});
