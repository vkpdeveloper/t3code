import { useAtomValue } from "@effect/atom-react";
import type { MachineHealth } from "@t3tools/client-runtime/machine-presentation";
import {
  createMachinesEnvironmentAtoms,
  createMachinesViewAtom,
  hostResourcesHealth,
  type MachinesView,
  NO_MACHINES,
} from "@t3tools/client-runtime/state/machines";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";
import { useState } from "react";
import { environmentCatalog } from "../connection/catalog";
import { connectionAtomRuntime } from "../connection/runtime";
import { environmentHostPressureAtom, environmentPresentations } from "./presentation";
import { serverEnvironment } from "./server";

export const machinesEnvironment = createMachinesEnvironmentAtoms(connectionAtomRuntime);

const machinesAtom = createMachinesViewAtom({
  label: "web-machines",
  machines: machinesEnvironment,
  catalogValueAtom: environmentCatalog.catalogValueAtom,
  presentationsAtom: environmentPresentations.presentationsAtom,
  hostPressureAtom: environmentHostPressureAtom,
  hostResources: serverEnvironment.liveHostResources,
});

const IDLE_MACHINES_ATOM = Atom.make(NO_MACHINES).pipe(Atom.withLabel("web-machines:idle"));

/**
 * Every machine, once each, while `active`. Hidden, it keeps its last value and unsubscribes, so
 * servers stop their SSH work.
 */
export function useMachines(active: boolean): MachinesView {
  const view = useAtomValue(active ? machinesAtom : IDLE_MACHINES_ATOM);
  const [held, setHeld] = useState(view);
  if (active && view !== held) setHeld(view);
  return active ? view : held;
}

/** The verdict on an environment's own machine, from the sample a thread's details already read. */
export const environmentMachineHealthAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make((get): MachineHealth | null => {
    const result = get(serverEnvironment.liveHostResources({ environmentId, input: {} }));
    const presentation = get(environmentPresentations.presentationAtom(environmentId));
    if (!AsyncResult.isSuccess(result) || presentation === null) return null;
    return hostResourcesHealth({
      environmentId,
      connection: presentation.connection,
      sample: result.value,
      hostPressure: get(environmentHostPressureAtom).get(environmentId),
      previous: Option.getOrNull(get.self<MachineHealth | null>()),
    });
  }).pipe(Atom.withLabel(`web-environment-machine-health:${environmentId}`)),
);
