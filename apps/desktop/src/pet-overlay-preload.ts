import type { BotPetCare } from "@t3tools/contracts/botPets";
import type {
  DesktopPetOverlayBridge,
  DesktopPetOverlayLayout,
  DesktopPetOverlaySnapshot,
} from "@t3tools/contracts/ipc";
import { contextBridge, ipcRenderer, webFrame } from "electron";

import {
  PET_OVERLAY_ACT_CHANNEL,
  PET_OVERLAY_CARE_CHANNEL,
  PET_OVERLAY_DRAG_CHANNEL,
  PET_OVERLAY_FOLLOW_CHANNEL,
  PET_OVERLAY_HIT_RECTS_CHANNEL,
  PET_OVERLAY_INTERACTIVE_CHANNEL,
  PET_OVERLAY_LOOK_FAILED_CHANNEL,
  PET_OVERLAY_MENU_CHANNEL,
  PET_OVERLAY_RESTORE_CHANNEL,
  PET_OVERLAY_ROAM_CHANNEL,
  PET_OVERLAY_ROOM_CHANNEL,
  PET_OVERLAY_SNAPSHOT_CHANNEL,
  PET_OVERLAY_TYPING_CHANNEL,
  PET_OVERLAY_VISIT_CHANNEL,
} from "./ipc/channels.ts";

type Update = { snapshot: DesktopPetOverlaySnapshot; layout: DesktopPetOverlayLayout };

// The first update can arrive before the page subscribes, so the latest one is kept.
let latest: Update | null = null;
const listeners = new Set<(snapshot: Update["snapshot"], layout: Update["layout"]) => void>();
ipcRenderer.on(PET_OVERLAY_SNAPSHOT_CHANNEL, (_event, update: Update) => {
  latest = update;
  for (const listener of listeners) listener(update.snapshot, update.layout);
});

contextBridge.exposeInMainWorld("petOverlay", {
  onSnapshot: (listener) => {
    listeners.add(listener);
    if (latest !== null) listener(latest.snapshot, latest.layout);
    return () => {
      listeners.delete(listener);
    };
  },
  act: (action) => ipcRenderer.send(PET_OVERLAY_ACT_CHANNEL, action),
  restore: (anchor) => ipcRenderer.send(PET_OVERLAY_RESTORE_CHANNEL, anchor),
  drag: (phase) => ipcRenderer.send(PET_OVERLAY_DRAG_CHANNEL, phase),
  roam: (move) => ipcRenderer.send(PET_OVERLAY_ROAM_CHANNEL, move),
  setRoom: (room) => ipcRenderer.send(PET_OVERLAY_ROOM_CHANNEL, room),
  zoomFactor: () => webFrame.getZoomFactor(),
  setInteractive: (interactive) => ipcRenderer.send(PET_OVERLAY_INTERACTIVE_CHANNEL, interactive),
  setTyping: (typing) => ipcRenderer.send(PET_OVERLAY_TYPING_CHANNEL, typing),
  setHitRects: (rects) => ipcRenderer.send(PET_OVERLAY_HIT_RECTS_CHANNEL, rects),
  showMenu: (target) => ipcRenderer.send(PET_OVERLAY_MENU_CHANNEL, target),
  visit: (visiting) => ipcRenderer.send(PET_OVERLAY_VISIT_CHANNEL, visiting),
  onCare: (listener) => {
    const onCare = (_event: Electron.IpcRendererEvent, care: BotPetCare) => listener(care);
    ipcRenderer.on(PET_OVERLAY_CARE_CHANNEL, onCare);
    return () => {
      ipcRenderer.off(PET_OVERLAY_CARE_CHANNEL, onCare);
    };
  },
  onFollow: (listener) => {
    const onFollow = (_event: Electron.IpcRendererEvent, dx: number) => listener(dx);
    ipcRenderer.on(PET_OVERLAY_FOLLOW_CHANNEL, onFollow);
    return () => {
      ipcRenderer.off(PET_OVERLAY_FOLLOW_CHANNEL, onFollow);
    };
  },
  onLookFailed: (listener) => {
    const onFailed = (_event: Electron.IpcRendererEvent, reason: string) => listener(reason);
    ipcRenderer.on(PET_OVERLAY_LOOK_FAILED_CHANNEL, onFailed);
    return () => {
      ipcRenderer.off(PET_OVERLAY_LOOK_FAILED_CHANNEL, onFailed);
    };
  },
} satisfies DesktopPetOverlayBridge);
