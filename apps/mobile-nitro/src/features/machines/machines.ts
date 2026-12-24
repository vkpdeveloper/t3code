import { RegistryContext } from "@effect/atom-react";
import {
  createMachinesEnvironmentAtoms,
  createMachinesViewAtom,
  type MachinesView,
  NO_MACHINES,
} from "@t3tools/client-runtime/state/machines";
import { useContext, useRef, useSyncExternalStore } from "react";

import { connectionAtomRuntime } from "../../connection/runtime.ts";
import { environmentCatalog, environmentPresentations } from "../../state/environments.ts";
import { serverEnvironment } from "../../state/server.ts";

export const machinesEnvironment = createMachinesEnvironmentAtoms(connectionAtomRuntime);

const machinesAtom = createMachinesViewAtom({
  label: "nitro-machines",
  machines: machinesEnvironment,
  catalogValueAtom: environmentCatalog.catalogValueAtom,
  presentationsAtom: environmentPresentations.presentationsAtom,
  hostResources: serverEnvironment.liveHostResources,
});

/**
 * Every machine, once each, while `active`. Hidden, it keeps its last value and unsubscribes, so
 * servers stop their SSH work.
 */
export function useMachines(active: boolean): MachinesView {
  const registry = useContext(RegistryContext);
  const held = useRef<MachinesView | null>(null);
  const subscribe = (onChange: () => void) =>
    active ? registry.subscribe(machinesAtom, onChange) : () => undefined;
  return useSyncExternalStore(subscribe, () => {
    if (active) held.current = registry.get(machinesAtom);
    return held.current ?? NO_MACHINES;
  });
}
