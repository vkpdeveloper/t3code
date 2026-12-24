import type {
  DesktopDriftOverlayBridge,
  DriftOverlayState,
  DriftScreenRoom,
} from "@t3tools/contracts/ipc";
import { contextBridge, ipcRenderer } from "electron";

import {
  DRIFT_OVERLAY_LEVEL_CHANNEL,
  DRIFT_OVERLAY_ROOM_CHANNEL,
  DRIFT_OVERLAY_STATE_CHANNEL,
  DRIFT_OVERLAY_STOP_CHANNEL,
} from "./ipc/channels.ts";

// The first state can arrive before the page subscribes, so the latest one is kept.
let latest: DriftOverlayState | null = null;
const listeners = new Set<(state: DriftOverlayState) => void>();
ipcRenderer.on(DRIFT_OVERLAY_STATE_CHANNEL, (_event, state: DriftOverlayState) => {
  latest = state;
  for (const listener of listeners) listener(state);
});
let room: DriftScreenRoom | null = null;
const roomListeners = new Set<(room: DriftScreenRoom) => void>();
ipcRenderer.on(DRIFT_OVERLAY_ROOM_CHANNEL, (_event, next: DriftScreenRoom) => {
  room = next;
  for (const listener of roomListeners) listener(next);
});
const levelListeners = new Set<(level: number) => void>();
ipcRenderer.on(DRIFT_OVERLAY_LEVEL_CHANNEL, (_event, level: number) => {
  for (const listener of levelListeners) listener(level);
});

contextBridge.exposeInMainWorld("driftOverlay", {
  onState: (listener) => {
    listeners.add(listener);
    if (latest !== null) listener(latest);
    return () => {
      listeners.delete(listener);
    };
  },
  onRoom: (listener) => {
    roomListeners.add(listener);
    if (room !== null) listener(room);
    return () => {
      roomListeners.delete(listener);
    };
  },
  onLevel: (listener) => {
    levelListeners.add(listener);
    return () => {
      levelListeners.delete(listener);
    };
  },
  stop: () => ipcRenderer.send(DRIFT_OVERLAY_STOP_CHANNEL),
} satisfies DesktopDriftOverlayBridge);
