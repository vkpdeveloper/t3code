import {
  createMachinesEnvironmentAtoms,
  createMachinesViewAtom,
  type MachinesView,
  NO_MACHINES,
} from "@t3tools/client-runtime/state/machines";
import * as Atom from "effect/reactivity/Atom";
import { useAtomValueWhileVisible } from "../features/home/home-route-visibility";
import { environmentCatalog } from "../connection/catalog";
import { connectionAtomRuntime } from "../connection/runtime";
import { environmentPresentations } from "./presentation";
import { serverEnvironment } from "./server";

export const machinesEnvironment = createMachinesEnvironmentAtoms(connectionAtomRuntime);

const machinesAtom = createMachinesViewAtom({
  label: "mobile-machines",
  machines: machinesEnvironment,
  catalogValueAtom: environmentCatalog.catalogValueAtom,
  presentationsAtom: environmentPresentations.presentationsAtom,
  hostResources: serverEnvironment.liveHostResources,
});

const IDLE_MACHINES_ATOM = Atom.make(NO_MACHINES).pipe(Atom.withLabel("mobile-machines:idle"));

/**
 * Every machine, once each, while `active`. Hidden, it keeps its last value and unsubscribes, so
 * servers stop their SSH work.
 */
export function useMachines(active: boolean): MachinesView {
  return useAtomValueWhileVisible(active ? machinesAtom : IDLE_MACHINES_ATOM, active);
}
