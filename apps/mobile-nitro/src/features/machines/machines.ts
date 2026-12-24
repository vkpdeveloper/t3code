import { RegistryContext } from "@effect/atom-react";
import {
  createMachinesEnvironmentAtoms,
  mergeMachineSources,
  type MachineEntry,
  type MachineSource,
} from "@t3tools/client-runtime/state/machines";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { EnvironmentMachineKind } from "@t3tools/contracts/environment";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useContext, useRef, useSyncExternalStore } from "react";

import { connectionAtomRuntime } from "../../connection/runtime.ts";
import { environmentCatalog, environmentPresentations } from "../../state/environments.ts";

const machinesEnvironment = createMachinesEnvironmentAtoms(connectionAtomRuntime);

export interface MachineListEntry extends MachineEntry {
  readonly machineKind: EnvironmentMachineKind;
}

interface MachinesView {
  readonly ready: boolean;
  readonly entries: ReadonlyArray<MachineListEntry>;
}

/** apps/mobile's machinesAtom: every connected environment's machines while something reads it. */
const machinesAtom = Atom.make((get): MachinesView => {
  const presentations = get(environmentPresentations.presentationsAtom);
  const kinds = new Map<EnvironmentId, EnvironmentMachineKind>();
  const sources: MachineSource[] = [];
  for (const [environmentId, presentation] of presentations) {
    if (!presentation.entry.enabled) continue;
    kinds.set(environmentId, resolveEnvironmentMachineKind(presentation.serverConfig));
    const connected = presentation.connection.phase === "connected";
    const key = { environmentId, input: {} };
    const machines = connected ? get(machinesEnvironment.state(key)) : null;
    // An older server has no linked stream; it then relays no machines.
    const linked = connected ? get(machinesEnvironment.linked(key)) : null;
    sources.push({
      environmentId,
      label: presentation.entry.target.label,
      connected,
      machines: machines !== null && AsyncResult.isSuccess(machines) ? machines.value : null,
      linked: linked !== null && AsyncResult.isSuccess(linked) ? linked.value : [],
    });
  }
  // Connected environments first: they report their own machines and relay the rest.
  sources.sort(
    (left, right) =>
      Number(right.connected) - Number(left.connected) || left.label.localeCompare(right.label),
  );
  return {
    ready: get(environmentCatalog.catalogValueAtom).isReady,
    entries: mergeMachineSources(sources).map((entry) => ({
      ...entry,
      machineKind:
        entry.kind === "environment" ? (kinds.get(entry.environmentId) ?? "server") : "server",
    })),
  };
}).pipe(Atom.withLabel("nitro-machines"));

const IDLE_MACHINES: MachinesView = { ready: false, entries: [] };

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
    return held.current ?? IDLE_MACHINES;
  });
}
