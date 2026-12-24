import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { OrchestrationV2RunStatus } from "@t3tools/contracts/orchestrationV2";

export interface RunFolds {
  readonly expandedRunIds: ReadonlySet<RunId>;
  /** The ended run the timeline opened by itself, so only that one closes by itself. */
  readonly autoExpandedRunId: RunId | null;
}

interface LatestRun {
  readonly runId: RunId;
  readonly status: OrchestrationV2RunStatus;
}

export const INITIAL_RUN_FOLDS: RunFolds = {
  expandedRunIds: new Set(),
  autoExpandedRunId: null,
};

export function expandRunFold(folds: RunFolds, runId: RunId): RunFolds {
  if (folds.expandedRunIds.has(runId)) return folds;
  return { ...folds, expandedRunIds: new Set(folds.expandedRunIds).add(runId) };
}

function collapseRunFold(folds: RunFolds, runId: RunId): RunFolds {
  const expandedRunIds = new Set(folds.expandedRunIds);
  expandedRunIds.delete(runId);
  return {
    expandedRunIds,
    autoExpandedRunId: folds.autoExpandedRunId === runId ? null : folds.autoExpandedRunId,
  };
}

export function toggleRunFold(folds: RunFolds, runId: RunId): RunFolds {
  return folds.expandedRunIds.has(runId)
    ? collapseRunFold(folds, runId)
    : expandRunFold(folds, runId);
}

const WORKING_STATUSES = new Set<OrchestrationV2RunStatus>([
  "preparing",
  "starting",
  "running",
  "waiting",
]);

/**
 * An interrupted run opens its fold, and the next run closes it again. Folds the reader opened stay.
 * `foldingMovesText`: the text on screen would jump if the ended run's work folded away, so its
 * fold opens as well.
 */
export function runFoldsAfterLatestRunChange(
  folds: RunFolds,
  previous: LatestRun,
  latest: LatestRun,
  foldingMovesText = false,
): RunFolds {
  const sameRun = latest.runId === previous.runId;
  if (!sameRun && !foldingMovesText) {
    return folds.autoExpandedRunId === previous.runId
      ? collapseRunFold(folds, previous.runId)
      : folds;
  }
  const opens = foldingMovesText
    ? WORKING_STATUSES.has(previous.status) && !(sameRun && WORKING_STATUSES.has(latest.status))
    : previous.status === "running" && latest.status === "interrupted";
  if (!opens || folds.expandedRunIds.has(previous.runId)) return folds;
  return { ...expandRunFold(folds, previous.runId), autoExpandedRunId: previous.runId };
}
