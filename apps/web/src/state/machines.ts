import { useAtomValue } from "@effect/atom-react";
import {
  createMachinesEnvironmentAtoms,
  type MachinesState,
} from "@t3tools/client-runtime/state/machines";
import type { EnvironmentId } from "@t3tools/contracts";
import { AsyncResult, Atom } from "effect/reactivity";

import { connectionAtomRuntime } from "../connection/runtime";
import { environmentAtomList, environmentIdsKey } from "./environmentAtomList";

export const machinesEnvironment = createMachinesEnvironmentAtoms(connectionAtomRuntime);

const IDLE_MACHINES_ATOM = Atom.make(AsyncResult.initial<MachinesState, never>()).pipe(
  Atom.withLabel("environment-data:machines:idle"),
);

/** The environment's machine agent cards while `active`; null before they arrive or on an older server. */
export function useEnvironmentMachineCards(
  environmentId: EnvironmentId,
  active: boolean,
): MachinesState | null {
  const result = useAtomValue(
    active ? machinesEnvironment.state({ environmentId, input: {} }) : IDLE_MACHINES_ATOM,
  );
  return AsyncResult.isSuccess(result) ? result.value : null;
}

const machinesListsAtom = environmentAtomList("machines:lists", (environmentId) =>
  machinesEnvironment.state({ environmentId, input: {} }),
);

/** Online SSH machines that these environments' servers report on. */
export function useOnlineSshMachineCount(environmentIds: ReadonlyArray<EnvironmentId>): number {
  const results = useAtomValue(machinesListsAtom(environmentIdsKey(environmentIds)));
  let count = 0;
  for (const result of results) {
    if (!AsyncResult.isSuccess(result)) continue;
    count += result.value.cards.filter(
      (card) => card.kind === "ssh" && card.status === "online",
    ).length;
  }
  return count;
}
