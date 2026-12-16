import { useSyncExternalStore } from "react";

/**
 * Drift's shortcut as the desktop holds it. Settings suspends it while recording a new one, since
 * a registered global shortcut never reaches the page, and shows when the system refused it.
 */
export interface DriftShortcutState {
  readonly suspended: boolean;
  /** Null until the desktop answers, and while Drift is off. */
  readonly registered: boolean | null;
}

let state: DriftShortcutState = { suspended: false, registered: null };
const listeners = new Set<() => void>();

function update(next: Partial<DriftShortcutState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useDriftShortcutState(): DriftShortcutState {
  return useSyncExternalStore(subscribe, () => state);
}

export const setDriftShortcutSuspended = (suspended: boolean) => update({ suspended });
export const setDriftShortcutRegistered = (registered: boolean | null) => update({ registered });
