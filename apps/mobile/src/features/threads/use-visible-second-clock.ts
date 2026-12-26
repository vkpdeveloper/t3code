import { durationClock, secondTick } from "@t3tools/client-runtime/clock";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { use, useMemo, useSyncExternalStore } from "react";

import { useAppActive } from "../../lib/appState";
import { useIsFocusedWhile } from "../../lib/useIsFocusedWhile";
import { usePaneRole } from "../../components/ui/Pane";
import { NativeWorkspaceTabActivityContext } from "../../native/v5-workspace-context";

const subscribeNever = () => () => undefined;
const readNow = (nowMs: number) => nowMs;

/** Epoch ms of the shared second tick while visible; see useVisibleSecondClockValue. */
export function useVisibleSecondClock(enabled: boolean): number {
  return useVisibleSecondClockValue(enabled, readNow);
}

/**
 * Retained routes stay mounted when hidden, so an ungated tick would keep
 * re-rendering them. Every visible label shares one module-level tick and
 * re-renders only when `read` of it changes, so a label showing minutes
 * renders once a minute.
 */
export function useVisibleSecondClockValue<A>(enabled: boolean, read: (nowMs: number) => A): A {
  return useVisibleClock(secondTick, enabled, read);
}

/** The environment's clock, ticking while `startedAtMs`, stamped by its host, is set. */
export function useVisibleElapsedClock(
  environmentId: EnvironmentId,
  startedAtMs: number | null,
): number {
  const clock = useMemo(
    () => durationClock(environmentId, startedAtMs ?? Number.NaN),
    [environmentId, startedAtMs],
  );
  return useVisibleClock(clock, startedAtMs !== null, readNow);
}

function useVisibleClock<A>(
  clock: typeof secondTick,
  enabled: boolean,
  read: (nowMs: number) => A,
): A {
  // The sidebar's route stays unfocused under the page beside it.
  const inSidebar = usePaneRole() === "sidebar";
  const appActive = useAppActive();
  // A hidden Android tab keeps its routes mounted and focused.
  const tabActive = use(NativeWorkspaceTabActivityContext)?.active ?? true;
  const focused = useIsFocusedWhile(enabled && !inSidebar && appActive && tabActive);
  const ticking = enabled && (focused || inSidebar) && appActive && tabActive;
  // While paused the snapshot still reads the shared tick, so resuming shows
  // the current time rather than the one the clock stopped on.
  const getSnapshot = () => read(clock.getSnapshot());
  return useSyncExternalStore(ticking ? clock.subscribe : subscribeNever, getSnapshot, getSnapshot);
}
