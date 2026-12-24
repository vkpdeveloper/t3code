import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { RelayAgentActivityState } from "@t3tools/contracts/relay";
import {
  type AndroidAgentActivityBaseline,
  buildAndroidAgentActivityMessage,
} from "@t3tools/shared/agentActivity";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import type * as AtomRegistry from "effect/reactivity/AtomRegistry";

import type * as EnvironmentRegistry from "../connection/registry.ts";
import { subscribeAgentActivity } from "../rpc/client.ts";
import { type EnvironmentCatalogState, enabledEnvironmentIds } from "./connections.ts";
import { followStreamInEnvironment } from "./environmentStreams.ts";
import { resolveThreadAlertKinds } from "./threadAlertKinds.ts";

const NO_ROWS: ReadonlyArray<RelayAgentActivityState> = [];

/** Every enabled machine's current agent activity rows, read over its own connection. */
export function createLocalAgentActivityRowsAtom<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry.EnvironmentRegistry | R, E>,
  catalogValueAtom: Atom.Atom<EnvironmentCatalogState>,
) {
  // A disconnected machine keeps its last rows; they expire by age and its next snapshot replaces them.
  const environmentRowsAtom = Atom.family((environmentId: EnvironmentId) =>
    runtime
      .atom(followStreamInEnvironment(environmentId, subscribeAgentActivity()), {
        initialValue: NO_ROWS,
      })
      .pipe(Atom.withLabel(`local-agent-activity:${environmentId}`)),
  );
  return Atom.make((get) =>
    [...enabledEnvironmentIds(get(catalogValueAtom))].flatMap((environmentId) =>
      AsyncResult.getOrElse(get(environmentRowsAtom(environmentId)), () => NO_ROWS),
    ),
  ).pipe(Atom.withLabel("local-agent-activity-rows"));
}

function sameRows(
  a: ReadonlyArray<RelayAgentActivityState>,
  b: ReadonlyArray<RelayAgentActivityState>,
): boolean {
  return a.length === b.length && a.every((row, index) => row === b[index]);
}

/**
 * Renders agent activity with the same `agent_activity` payload T3 Connect sends over FCM, so a
 * device with no account gets the same alerts and ongoing card. Returns the stop function.
 */
export function followLocalAgentActivity(input: {
  readonly registry: AtomRegistry.AtomRegistry;
  readonly rowsAtom: Atom.Atom<ReadonlyArray<RelayAgentActivityState>>;
  readonly preferences: () => {
    readonly liveActivitiesEnabled: boolean;
    readonly notificationsOnlyWhenNeeded: boolean;
  };
  readonly present: (data: Record<string, string>) => void;
}): () => void {
  // Only the first message runs without a baseline: it repaints the card without alerting.
  let baseline: AndroidAgentActivityBaseline | null = null;
  let lastRows: ReadonlyArray<RelayAgentActivityState> | null = null;
  return input.registry.subscribe(
    input.rowsAtom,
    (rows) => {
      if (lastRows !== null && sameRows(lastRows, rows)) return;
      lastRows = rows;
      const { liveActivitiesEnabled, notificationsOnlyWhenNeeded } = input.preferences();
      const { data, next } = buildAndroidAgentActivityMessage({
        previous: baseline,
        rows,
        preferences: {
          liveActivitiesEnabled,
          notificationsEnabled: true,
          ...resolveThreadAlertKinds(notificationsOnlyWhenNeeded),
        },
        // oxlint-disable-next-line effecttsgo/global-date -- Rows expire by wall-clock age, as on the relay.
        nowMs: Date.now(),
      });
      baseline = next;
      if (data !== null) input.present(data);
    },
    { immediate: true },
  );
}
