import { useAtomValue } from "@effect/atom-react";
import {
  createMachinesEnvironmentAtoms,
  mergeMachineSources,
  type MachineEntry,
  type MachinesState,
} from "@t3tools/client-runtime/state/machines";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";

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

const linkedListsAtom = environmentAtomList("machines:linked", (environmentId) =>
  machinesEnvironment.linked({ environmentId, input: {} }),
);

/**
 * Every machine once, across these environments and the ones their servers are linked to.
 * Only connected environments are subscribed; the rest still keep their own machine from showing
 * again as an SSH machine.
 */
export function useMachineEntries(
  environments: ReadonlyArray<{
    readonly environmentId: EnvironmentId;
    readonly label: string;
    readonly connected: boolean;
  }>,
  active: boolean,
): ReadonlyArray<MachineEntry> {
  const subscribed = active ? environments.filter((environment) => environment.connected) : [];
  const key = environmentIdsKey(subscribed.map((environment) => environment.environmentId));
  const machines = useAtomValue(machinesListsAtom(key));
  const linked = useAtomValue(linkedListsAtom(key));
  return mergeMachineSources(
    environments.map((environment) => {
      const index = subscribed.indexOf(environment);
      const state = index === -1 ? undefined : machines[index];
      const links = index === -1 ? undefined : linked[index];
      return {
        ...environment,
        machines: state !== undefined && AsyncResult.isSuccess(state) ? state.value : null,
        // An older server has no linked stream; it then relays no machines.
        linked: links !== undefined && AsyncResult.isSuccess(links) ? links.value : [],
      };
    }),
  );
}
