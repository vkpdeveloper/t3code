import type { DesktopDriftOverlayBridge, DriftOverlayState } from "@t3tools/contracts";
import { contextBridge, ipcRenderer } from "electron";

import { DRIFT_OVERLAY_STATE_CHANNEL, DRIFT_OVERLAY_STOP_CHANNEL } from "./ipc/channels.ts";

// The first state can arrive before the page subscribes, so the latest one is kept.
let latest: DriftOverlayState | null = null;
const listeners = new Set<(state: DriftOverlayState) => void>();
ipcRenderer.on(DRIFT_OVERLAY_STATE_CHANNEL, (_event, state: DriftOverlayState) => {
  latest = state;
  for (const listener of listeners) listener(state);
});

contextBridge.exposeInMainWorld("driftOverlay", {
  onState: (listener) => {
    listeners.add(listener);
    if (latest !== null) listener(latest);
    return () => {
      listeners.delete(listener);
    };
  },
  stop: () => ipcRenderer.send(DRIFT_OVERLAY_STOP_CHANNEL),
} satisfies DesktopDriftOverlayBridge);
