import {
  createLocalAgentActivityRowsAtom,
  followLocalAgentActivity,
} from "@t3tools/client-runtime/state/local-agent-activity";
import { msg } from "gt-i18n";
import { Platform } from "nitro-ui-core";

import { connectionAtomRuntime } from "../../connection/runtime.ts";
import { m } from "../../i18n/messages.ts";
import { currentAppState, onAppStateChange } from "../../platform/deviceSignals.ts";
import { appUrlScheme, t3Platform } from "../../platform/native.ts";
import { environmentCatalog } from "../../state/environmentCatalog.ts";
import type { Preferences } from "../../state/preferences.logic.ts";
import { preferencesAtom, readPreferences } from "../../state/preferences.ts";
import { appAtomRegistry } from "../../state/registry.ts";

/** True when agent activity reaches this device over its own connections, without T3 Connect. */
export function androidBackgroundConnectionEnabled(preferences: Preferences): boolean {
  return Platform.OS === "android" && preferences.androidBackgroundConnectionEnabled;
}

/** The runtime the background connection starts once the app is swiped away; it has no window. */
export function isAndroidBackgroundRuntime(): boolean {
  return Platform.OS === "android" && t3Platform().isAndroidBackgroundRuntime();
}

const activityRowsAtom = createLocalAgentActivityRowsAtom(
  connectionAtomRuntime,
  environmentCatalog.catalogValueAtom,
);

let installed = false;

/**
 * App-lifetime, and the only thing a background runtime does: keeps the foreground service and the
 * activity listener in step with the Background connection preference and notification permission.
 * The settings switch only saves the preference, so launch and the switch share this path.
 */
export function installAndroidBackgroundConnection(): void {
  if (Platform.OS !== "android" || installed) return;
  installed = true;
  const platform = t3Platform();
  let enabled: boolean | null = null;
  let configuredOngoing: boolean | null = null;
  let stopListening: (() => void) | null = null;
  let generation = 0;

  const stop = () => {
    stopListening?.();
    stopListening = null;
    platform.stopAndroidBackgroundConnection();
  };

  const reconcile = async () => {
    const run = ++generation;
    if (!enabled) {
      stop();
      return;
    }
    const permission = await platform.getNotificationPermission().catch(() => "denied");
    if (run !== generation) return;
    if (permission !== "granted") {
      stop();
      return;
    }
    // Android 12+ refuses to start a foreground service from the background, so a launch outside
    // the foreground starts it on the next return. A running service, including one that started
    // this runtime, only needs to hear that JS is watching.
    if (currentAppState() === "active" || platform.isAndroidBackgroundConnectionRunning()) {
      platform.startAndroidBackgroundConnection(
        m(msg("Watching for agent activity")),
        m(msg("Background connection")),
      );
    }
    stopListening ??= followLocalAgentActivity({
      registry: appAtomRegistry,
      rowsAtom: activityRowsAtom,
      preferences: () => readPreferences(),
      present: (data) => platform.presentAndroidLocalAgentActivity(data),
    });
  };

  appAtomRegistry.subscribe(
    preferencesAtom,
    (preferences) => {
      const nextEnabled = androidBackgroundConnectionEnabled(preferences);
      // Local cards follow the same ongoing activity preference as T3 Connect pushes.
      if (nextEnabled && preferences.liveActivitiesEnabled !== configuredOngoing) {
        configuredOngoing = preferences.liveActivitiesEnabled;
        platform.configureAndroidLocalAgentNotifications(
          appUrlScheme(platform.getAppBuild().bundleId),
          configuredOngoing,
        );
      }
      if (nextEnabled === enabled) return;
      enabled = nextEnabled;
      void reconcile();
    },
    { immediate: true },
  );
  onAppStateChange((state) => {
    if (enabled && state === "active") void reconcile();
  });
}
