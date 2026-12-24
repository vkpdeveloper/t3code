import {
  createLocalAgentActivityRowsAtom,
  followLocalAgentActivity,
} from "@t3tools/client-runtime/state/local-agent-activity";
import * as AsyncResult from "effect/reactivity/AsyncResult";

import { environmentCatalog } from "../../connection/catalog";
import { connectionAtomRuntime } from "../../connection/runtime";
import { appAtomRegistry } from "../../state/atom-registry";
import { mobilePreferencesAtom } from "../../state/preferences";
import { presentAndroidLocalAgentActivity } from "./androidNotifications";

const activityRowsAtom = createLocalAgentActivityRowsAtom(
  connectionAtomRuntime,
  environmentCatalog.catalogValueAtom,
);

let stopListening: (() => void) | null = null;

/** Follows every saved machine's agent activity feed, including machines added later. */
export function startLocalAgentActivityListener(): void {
  if (stopListening !== null) return;
  stopListening = followLocalAgentActivity({
    registry: appAtomRegistry,
    rowsAtom: activityRowsAtom,
    preferences: () => {
      const result = appAtomRegistry.get(mobilePreferencesAtom);
      const preferences = AsyncResult.isSuccess(result) ? result.value : null;
      return {
        liveActivitiesEnabled: preferences?.liveActivitiesEnabled !== false,
        notificationsOnlyWhenNeeded: preferences?.notificationsOnlyWhenNeeded === true,
      };
    },
    present: presentAndroidLocalAgentActivity,
  });
}

export function stopLocalAgentActivityListener(): void {
  stopListening?.();
  stopListening = null;
}
