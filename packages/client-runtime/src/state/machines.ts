import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  type LinkedMachinesStreamEvent,
  LOCAL_MACHINE_CARD_ID,
  type MachineCard,
  type MachineHistoryPoint,
  type MachinesStreamEvent,
} from "@t3tools/contracts/machineAgent";
import { WS_METHODS } from "@t3tools/contracts/rpc";
import type * as Atom from "effect/reactivity/Atom";
import * as Stream from "effect/Stream";

import type { EnvironmentRegistry } from "../connection/registry.ts";
import {
  createEnvironmentRpcCommand,
  createEnvironmentRpcSubscriptionAtomFamily,
} from "./runtime.ts";

export interface MachinesState {
  readonly cards: ReadonlyArray<MachineCard>;
  /** The last hour per card id, oldest first. */
  readonly history: Readonly<Record<string, ReadonlyArray<MachineHistoryPoint>>>;
}

const HISTORY_WINDOW_MS = 60 * 60_000;

/** Folds one server event into the state. The server sends the full state first on every (re)subscribe. */
export function applyMachinesEvent(
  state: MachinesState | null,
  event: MachinesStreamEvent,
): MachinesState | null {
  if (event.type === "cards") return { cards: event.cards, history: event.history };
  if (state === null) return null;
  switch (event.type) {
    case "removed": {
      const { [event.id]: _removed, ...history } = state.history;
      return { cards: state.cards.filter((card) => card.id !== event.id), history };
    }
    case "card": {
      const exists = state.cards.some((card) => card.id === event.card.id);
      return {
        cards: exists
          ? state.cards.map((card) => (card.id === event.card.id ? event.card : card))
          : [...state.cards, event.card],
        history:
          event.history === undefined
            ? state.history
            : { ...state.history, [event.card.id]: event.history },
      };
    }
    case "sample": {
      const cards = state.cards.map((card) =>
        card.id === event.id
          ? {
              ...card,
              snapshot: event.snapshot,
              pressure: event.pressure,
              latencyMs: event.latencyMs,
            }
          : card,
      );
      if (event.point === null) return { ...state, cards };
      const since = event.point.sampledAt - HISTORY_WINDOW_MS;
      const previous = (state.history[event.id] ?? []).filter(
        (point) => point.sampledAt > since && point.sampledAt < event.point!.sampledAt,
      );
      return { cards, history: { ...state.history, [event.id]: [...previous, event.point] } };
    }
  }
}

export interface LinkedMachines {
  readonly environmentId: EnvironmentId;
  readonly label: string;
  /** Null until the link answers, or after it stops. */
  readonly machines: MachinesState | null;
  readonly error: string | null;
}

function applyLinkedMachinesEvent(
  links: ReadonlyArray<LinkedMachines>,
  event: LinkedMachinesStreamEvent,
): ReadonlyArray<LinkedMachines> {
  switch (event.type) {
    case "links":
      return event.links.map(
        (link) =>
          links.find((known) => known.environmentId === link.environmentId) ?? {
            ...link,
            machines: null,
            error: null,
          },
      );
    case "machines":
      return links.map((link) =>
        link.environmentId === event.environmentId
          ? { ...link, machines: applyMachinesEvent(link.machines, event.event), error: null }
          : link,
      );
    case "unreachable":
      return links.map((link) =>
        link.environmentId === event.environmentId
          ? { ...link, machines: null, error: event.message }
          : link,
      );
  }
}

/** An environment this client reaches, with what its server reports. */
export interface MachineSource {
  readonly environmentId: EnvironmentId;
  readonly label: string;
  readonly connected: boolean;
  readonly machines: MachinesState | null;
  readonly linked: ReadonlyArray<LinkedMachines>;
}

export interface MachineEntry {
  /** Stable across sources, for list keys and navigation. */
  readonly key: string;
  readonly kind: "environment" | "ssh";
  readonly label: string;
  /** The environment whose server reports the card: the machine itself for an environment. */
  readonly environmentId: EnvironmentId;
  /** The connected environment it was relayed through, or null when this client reaches it. */
  readonly via: { readonly environmentId: EnvironmentId; readonly label: string } | null;
  /** False for a relayed environment whose link stopped answering, or a connection that dropped. */
  readonly reachable: boolean;
  readonly error: string | null;
  readonly card: MachineCard | null;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
}

/** `Vaibhav’s-MacBook-Air.local` and the label `Vaibhav’s MacBook Air` name the same machine. */
function machineName(name: string | null | undefined): string | null {
  const host =
    name
      ?.split(".", 1)[0]
      ?.toLowerCase()
      .replace(/[^a-z0-9]/g, "") ?? "";
  return host === "" ? null : host;
}

/**
 * One entry per machine across the environments this client reaches and their links. Machines
 * match by hostname (or an environment's label when it has no card), so one reached two ways, or
 * served by two environments, shows once. Direct beats relayed, and a reporting card beats none.
 */
export function mergeMachineSources(sources: ReadonlyArray<MachineSource>): MachineEntry[] {
  const environments: MachineEntry[] = [];
  const environmentIds = new Set<EnvironmentId>();
  const names = new Set<string>();
  const ssh: MachineEntry[] = [];

  const addEnvironment = (
    environmentId: EnvironmentId,
    label: string,
    via: MachineEntry["via"],
    reachable: boolean,
    error: string | null,
    machines: MachinesState | null,
  ) => {
    if (environmentIds.has(environmentId)) return;
    environmentIds.add(environmentId);
    const card = machines?.cards.find((candidate) => candidate.id === LOCAL_MACHINE_CARD_ID);
    for (const name of [machineName(label), machineName(card?.hostname)]) {
      if (name !== null) names.add(name);
    }
    environments.push({
      key: `environment:${environmentId}`,
      kind: "environment",
      label,
      environmentId,
      via,
      reachable,
      error,
      card: card ?? null,
      history: machines?.history[LOCAL_MACHINE_CARD_ID] ?? [],
    });
  };

  const collectSsh = (
    environmentId: EnvironmentId,
    via: MachineEntry["via"],
    machines: MachinesState | null,
  ) => {
    for (const card of machines?.cards ?? []) {
      if (card.kind !== "ssh") continue;
      ssh.push({
        key: `ssh:${environmentId}:${card.id}`,
        kind: "ssh",
        label: card.label,
        environmentId,
        via,
        reachable: true,
        error: card.error,
        card,
        history: machines?.history[card.id] ?? [],
      });
    }
  };

  for (const source of sources) {
    addEnvironment(
      source.environmentId,
      source.label,
      null,
      source.connected,
      null,
      source.machines,
    );
  }
  for (const source of sources) {
    const via = { environmentId: source.environmentId, label: source.label };
    for (const link of source.linked) {
      addEnvironment(
        link.environmentId,
        link.label,
        via,
        link.machines !== null,
        link.error,
        link.machines,
      );
    }
  }
  // Environments arrive direct first, so the first card for a hostname is the one to keep.
  const reporting = new Map<string, MachineEntry>();
  for (const entry of environments) {
    if (entry.card === null) continue;
    const name = machineName(entry.card.hostname) ?? entry.key;
    if (!reporting.has(name)) reporting.set(name, entry);
  }
  const kept = new Set(reporting.values());
  const reportingNames = new Set<string>();
  for (const entry of kept) {
    for (const name of [machineName(entry.label), machineName(entry.card?.hostname)]) {
      if (name !== null) reportingNames.add(name);
    }
  }
  const silentNames = new Set<string>();
  const entries = environments.filter((entry) => {
    if (entry.card !== null) return kept.has(entry);
    const name = machineName(entry.label);
    if (name === null) return true;
    if (reportingNames.has(name) || silentNames.has(name)) return false;
    silentNames.add(name);
    return true;
  });

  for (const source of sources) {
    collectSsh(source.environmentId, null, source.machines);
    const via = { environmentId: source.environmentId, label: source.label };
    for (const link of source.linked) collectSsh(link.environmentId, via, link.machines);
  }

  const chosen = new Map<string, MachineEntry>();
  for (const entry of ssh) {
    const name = machineName(entry.card?.hostname) ?? entry.key;
    if (names.has(name)) continue;
    const held = chosen.get(name);
    const online = entry.card?.status === "online";
    if (held === undefined || (online && held.card?.status !== "online")) chosen.set(name, entry);
  }
  return [...entries, ...chosen.values()];
}

export function createMachinesEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  return {
    state: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:machines:state",
      tag: WS_METHODS.subscribeMachines,
      // Leaving the page lets the server stop its SSH connections.
      idleTtlMs: 0,
      transform: (stream) =>
        stream.pipe(
          Stream.scan((): MachinesState | null => null, applyMachinesEvent),
          Stream.filter((state): state is MachinesState => state !== null),
        ),
    }),
    linked: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:machines:linked",
      tag: WS_METHODS.subscribeLinkedMachines,
      idleTtlMs: 0,
      transform: (stream) =>
        stream.pipe(Stream.scan((): ReadonlyArray<LinkedMachines> => [], applyLinkedMachinesEvent)),
    }),
    add: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:add",
      tag: WS_METHODS.machinesAdd,
    }),
    remove: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:remove",
      tag: WS_METHODS.machinesRemove,
    }),
    refresh: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:refresh",
      tag: WS_METHODS.machinesRefresh,
    }),
    action: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:action",
      tag: WS_METHODS.machinesAction,
    }),
  };
}
