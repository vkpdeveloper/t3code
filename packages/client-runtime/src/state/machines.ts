import {
  type MachineCard,
  type MachineHistoryPoint,
  type MachinesStreamEvent,
  WS_METHODS,
} from "@t3tools/contracts";
import * as Stream from "effect/Stream";
import type { Atom } from "effect/reactivity";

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
