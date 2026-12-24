import { useAtomValue } from "@effect/atom-react";
import { executeAtomQuery } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { IssueRef, IssueState } from "@t3tools/contracts/issue";
import * as Atom from "effect/reactivity/Atom";

import { appAtomRegistry } from "../rpc/atomRegistry";
import { issueEnvironment, refreshIssueLists } from "./issues";
import { useAtomCommand } from "./use-atom-command";

/** A state change sent and not yet read back; its identity tells a later move of the same issue apart. */
interface PendingIssueMove {
  readonly state: IssueState;
}

const pendingIssueMoves = Atom.make<ReadonlyMap<string, PendingIssueMove>>(new Map()).pipe(
  Atom.keepAlive,
  Atom.withLabel("issues:pending-moves"),
);
const pendingMoveKey = (environmentId: EnvironmentId, url: string) => `${environmentId}\n${url}`;

function updatePendingMoves(change: (moves: Map<string, PendingIssueMove>) => void) {
  const moves = new Map(appAtomRegistry.get(pendingIssueMoves));
  change(moves);
  appAtomRegistry.set(pendingIssueMoves, moves);
}

/** The state each issue shows: a move still in flight, on any surface, wins over the last read. */
export function useIssueStateOf(environmentId: EnvironmentId | null) {
  const moves = useAtomValue(pendingIssueMoves);
  return (issue: { readonly url: string; readonly state: IssueState }) =>
    (environmentId === null ? undefined : moves.get(pendingMoveKey(environmentId, issue.url)))
      ?.state ?? issue.state;
}

/**
 * Moves an issue at once and writes it in the background: every surface shows the new state
 * until the tracker answers, and a refusal puts the issue back. The caller reports the failure.
 */
export function useMoveIssue(environmentId: EnvironmentId | null) {
  const setState = useAtomCommand(issueEnvironment.setState, { reportFailure: false });
  return async (reference: IssueRef, issue: { readonly url: string }, state: IssueState) => {
    if (environmentId === null) return null;
    const key = pendingMoveKey(environmentId, issue.url);
    const move: PendingIssueMove = { state };
    updatePendingMoves((moves) => moves.set(key, move));
    const result = await setState({ environmentId, input: { ...reference, state: state.name } });
    if (result._tag === "Success") {
      // Held until the reads showing the issue answer again, so it never flashes back.
      const detail = issueEnvironment.detail({ environmentId, input: reference });
      await Promise.all([
        ...refreshIssueLists(environmentId).map((target) =>
          executeAtomQuery(appAtomRegistry, issueEnvironment.list(target), {
            reportFailure: false,
          }),
        ),
        ...(appAtomRegistry.getNodes().has(detail)
          ? [executeAtomQuery(appAtomRegistry, detail, { reportFailure: false })]
          : []),
      ]);
    }
    updatePendingMoves((moves) => {
      if (moves.get(key) === move) moves.delete(key);
    });
    return result;
  };
}
