import {
  type DriftAction,
  type DriftOverlayState,
  DriftOverlayStateSchema,
} from "@t3tools/contracts/ipc";
import { SnapShotKeyChord } from "@t3tools/contracts/settings";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";

import * as DesktopEnvironment from "../../app/DesktopEnvironment.ts";
import * as DesktopState from "../../app/DesktopState.ts";
import { getDesktopUrl } from "../../electron/ElectronProtocol.ts";
import * as ElectronWindow from "../../electron/ElectronWindow.ts";
import { activeWindow } from "../../snapShot/ActiveWindow.ts";
import { isWaylandSession, toElectronAccelerator } from "../../snapShot/snapShot.ts";
import * as DesktopIpc from "../DesktopIpc.ts";
import {
  DRIFT_ACTION_CHANNEL,
  DRIFT_OVERLAY_LEVEL_CHANNEL,
  DRIFT_OVERLAY_ROOM_CHANNEL,
  DRIFT_OVERLAY_STATE_CHANNEL,
  DRIFT_OVERLAY_STOP_CHANNEL,
  SET_DRIFT_LEVEL_CHANNEL,
  SET_DRIFT_OVERLAY_CHANNEL,
  SET_DRIFT_SHORTCUT_CHANNEL,
} from "../channels.ts";
import { ROOM_COLS, ROOM_ROWS, ROOM_SAMPLES_PER_CELL, screenRoom } from "./driftRoom.ts";

// Each look at the screen gets this long before text shows without it.
const ROOM_LOOK_TIMEOUT = "600 millis";

const HIDDEN: DriftOverlayState = {
  phase: "hidden",
  hearing: false,
  partial: null,
  error: null,
  screen: null,
};
// Room for the pill and what the user is saying; the page centers the pill in it.
const PILL_SIZE = { width: 420, height: 48 };
// A held shortcut repeats on X11, which would start and stop listening many times a second.
const KEY_REPEAT_MS = 400;

/**
 * Drift: a global shortcut turns it on and off in the app window, which listens and talks to
 * Drift's session on the server. A small pill near the top of the screen shows it, with the mic
 * level and a stop button, and a clear click-through window over the screen shows what Drift's
 * agent puts there. This process owns the shortcut and both windows.
 */
export const installDrift = Effect.fn("desktop.ipc.installDrift")(function* () {
  const ipc = yield* DesktopIpc.DesktopIpc;
  const environment = yield* DesktopEnvironment.DesktopEnvironment;
  const electronWindow = yield* ElectronWindow.ElectronWindow;
  const desktopState = yield* DesktopState.DesktopState;
  const runFork = Effect.runForkWith(yield* Effect.context<never>());
  const platform = environment.platform;
  // The window that runs Drift: the one that registered the shortcut.
  let controller: Electron.WebContents | null = null;
  let accelerator: string | null = null;
  let pill: Electron.BrowserWindow | null = null;
  let screenWindow: Electron.BrowserWindow | null = null;
  let state = HIDDEN;

  const tellApp = (action: DriftAction) => {
    if (controller !== null && !controller.isDestroyed())
      controller.send(DRIFT_ACTION_CHANNEL, action);
  };

  let lastPressMs = Number.NEGATIVE_INFINITY;
  const onShortcut = () => {
    const now = performance.now();
    const repeat = now - lastPressMs < KEY_REPEAT_MS;
    lastPressMs = now;
    if (repeat) return;
    tellApp({ kind: "toggle" });
  };

  const release = () => {
    if (accelerator !== null) Electron.globalShortcut.unregister(accelerator);
    accelerator = null;
    runFork(Ref.set(desktopState.driftOn, false));
  };

  const makeOverlayWindow = Effect.fn("desktop.drift.makeOverlayWindow")(function* (
    options: Electron.BrowserWindowConstructorOptions,
    hash: string,
  ) {
    const window = yield* electronWindow.create(
      {
        ...options,
        show: false,
        frame: false,
        transparent: true,
        backgroundColor: "#00000000",
        hasShadow: false,
        resizable: false,
        movable: false,
        minimizable: false,
        maximizable: false,
        fullscreenable: false,
        skipTaskbar: true,
        // Takes no focus from the app the user is in.
        focusable: false,
        alwaysOnTop: true,
        ...(platform === "darwin" ? { type: "panel" as const } : {}),
        webPreferences: {
          preload: environment.path.join(environment.dirname, "drift-overlay-preload.cjs"),
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
        },
      },
      { auxiliary: true },
    );
    window.setAlwaysOnTop(true, platform === "darwin" ? "floating" : "normal");
    if (platform === "darwin") {
      window.setVisibleOnAllWorkspaces(true, {
        visibleOnFullScreen: true,
        // Electron's temporary UIElement transformation would remove the app from the Dock.
        skipTransformProcessType: true,
      });
    }
    window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    window.webContents.on("will-navigate", (event) => event.preventDefault());
    window.webContents.on("did-finish-load", () => show());
    const url = new URL("drift-overlay.html", getDesktopUrl(environment.isDevelopment));
    url.hash = hash;
    void window.loadURL(url.href).catch(() => undefined);
    return window;
  });

  const ensurePill = Effect.gen(function* () {
    if (pill !== null && !pill.isDestroyed()) return pill;
    const window = yield* makeOverlayWindow(PILL_SIZE, "");
    window.on("closed", () => {
      if (pill === window) pill = null;
    });
    pill = window;
    return window;
  });

  const ensureScreenWindow = Effect.gen(function* () {
    if (screenWindow !== null && !screenWindow.isDestroyed()) return screenWindow;
    const window = yield* makeOverlayWindow({}, "screen");
    // Clicks go through to the apps underneath.
    window.setIgnoreMouseEvents(true);
    window.on("closed", () => {
      if (screenWindow === window) screenWindow = null;
    });
    screenWindow = window;
    return window;
  });

  /** Puts the pill where the user is, with the latest state, or takes it away. */
  const showPill = () => {
    const window = pill;
    if (window === null || window.isDestroyed() || window.webContents.isLoadingMainFrame()) return;
    window.webContents.send(DRIFT_OVERLAY_STATE_CHANNEL, state);
    if (state.phase === "hidden") {
      window.hide();
      return;
    }
    if (window.isVisible()) return;
    // Centered near the top of the screen the user is on, clear of the menu bar.
    const area = Electron.screen.getDisplayNearestPoint(
      Electron.screen.getCursorScreenPoint(),
    ).workArea;
    window.setBounds({
      x: Math.round(area.x + (area.width - PILL_SIZE.width) / 2),
      y: area.y + 12,
      ...PILL_SIZE,
    });
    window.showInactive();
  };

  /** Covers the work area of the screen the user is on with what Drift shows, or takes it away. */
  /** Whether T3 Code may picture the screen here without the system asking the user. */
  const canSeeScreen = () =>
    platform === "darwin"
      ? Electron.systemPreferences.getMediaAccessStatus("screen") === "granted"
      : platform === "win32" || !isWaylandSession(platform, process.env);

  const pictureScreen = async (display: Electron.Display) => {
    if (!canSeeScreen()) return null;
    const sources = await Electron.desktopCapturer.getSources({
      types: ["screen"],
      thumbnailSize: {
        width: ROOM_COLS * ROOM_SAMPLES_PER_CELL,
        height: ROOM_ROWS * ROOM_SAMPLES_PER_CELL,
      },
    });
    const source = sources.find((each) => each.display_id === String(display.id)) ?? sources[0];
    if (source === undefined || source.thumbnail.isEmpty()) return null;
    return { data: source.thumbnail.toBitmap(), ...source.thumbnail.getSize() };
  };

  /**
   * A quick look at what the screen holds, for the page to put text where it covers the least:
   * a small picture of the screen where T3 Code may take one, the front window, the pointer and
   * the pill. Nothing it sees leaves this process.
   */
  const measureRoom = Effect.fn("desktop.drift.measureRoom")(function* (display: Electron.Display) {
    const pointer = Electron.screen.getCursorScreenPoint();
    const pillBounds =
      pill !== null && !pill.isDestroyed() && pill.isVisible() ? pill.getBounds() : null;
    const [bitmap, frontWindow] = yield* Effect.all(
      [
        // A look that fails or takes too long is left out; the others still place the text.
        Effect.promise(() => pictureScreen(display).catch(() => null)).pipe(
          Effect.timeout(ROOM_LOOK_TIMEOUT),
          Effect.orElseSucceed(() => null),
        ),
        Effect.promise(() =>
          activeWindow(platform).then(
            (front) => front?.bounds ?? null,
            () => null,
          ),
        ).pipe(
          Effect.timeout(ROOM_LOOK_TIMEOUT),
          Effect.orElseSucceed(() => null),
        ),
      ],
      { concurrency: "unbounded" },
    );
    return screenRoom({
      area: display.workArea,
      display: display.bounds,
      bitmap,
      frontWindow,
      pointer,
      pill: pillBounds,
    });
  });

  /** The screen window looks at the screen once each time it comes up, before it shows. */
  let room: "none" | "measuring" | "ready" = "none";

  const showScreen = () => {
    const window = screenWindow;
    if (window === null || window.isDestroyed() || window.webContents.isLoadingMainFrame()) return;
    const screen = state.screen;
    if (screen === null) {
      room = "none";
      window.webContents.send(DRIFT_OVERLAY_STATE_CHANNEL, state);
      window.hide();
      return;
    }
    if (room === "measuring") return;
    if (room === "none") {
      room = "measuring";
      const display = Electron.screen.getDisplayNearestPoint(
        Electron.screen.getCursorScreenPoint(),
      );
      window.setBounds(display.workArea);
      runFork(
        measureRoom(display).pipe(
          Effect.tap((measured) =>
            Effect.sync(() => {
              room = "ready";
              if (!window.isDestroyed())
                window.webContents.send(DRIFT_OVERLAY_ROOM_CHANNEL, measured);
              showScreen();
            }),
          ),
        ),
      );
      return;
    }
    // The agent points in screen coordinates; the page draws in the window's own.
    const bounds = window.getBounds();
    const point =
      screen.point === null ? null : { x: screen.point.x - bounds.x, y: screen.point.y - bounds.y };
    window.webContents.send(DRIFT_OVERLAY_STATE_CHANNEL, {
      ...state,
      screen: { ...screen, point },
    });
    if (window.isVisible()) return;
    window.showInactive();
    // The pill stays above what Drift shows, so stop stays in reach.
    if (pill !== null && !pill.isDestroyed() && pill.isVisible()) pill.moveTop();
  };

  const show = () => {
    showPill();
    showScreen();
  };

  /** A hidden app window keeps running Drift at full speed while it listens and works. */
  const throttleController = () => {
    if (controller === null || controller.isDestroyed()) return;
    const owner = Electron.BrowserWindow.fromWebContents(controller);
    controller.setBackgroundThrottling(state.phase === "hidden" && owner?.isVisible() !== false);
  };

  const adopt = (sender: Electron.WebContents | undefined) => {
    if (sender === undefined || sender === controller) return;
    controller = sender;
    sender.once("destroyed", () => {
      if (controller !== sender) return;
      controller = null;
      release();
      state = HIDDEN;
      show();
    });
  };

  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: SET_DRIFT_SHORTCUT_CHANNEL,
      payload: Schema.NullOr(SnapShotKeyChord),
      result: Schema.Boolean,
      handler: Effect.fn("desktop.drift.setShortcut")(function* (shortcut, event) {
        adopt(event === undefined ? undefined : Electron.webContents.fromId(event.sender.id));
        const next = shortcut === null ? null : toElectronAccelerator(shortcut);
        if (next === accelerator) return next !== null;
        release();
        if (next === null) return false;
        if (!Electron.globalShortcut.register(next, onShortcut)) return false;
        accelerator = next;
        yield* Ref.set(desktopState.driftOn, true);
        // Ready before the first press, so the pill shows at once.
        yield* ensurePill;
        return true;
      }),
    }),
  );

  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: SET_DRIFT_OVERLAY_CHANNEL,
      payload: DriftOverlayStateSchema,
      result: Schema.Void,
      handler: Effect.fn("desktop.drift.setOverlay")(function* (next, event) {
        adopt(event === undefined ? undefined : Electron.webContents.fromId(event.sender.id));
        state = next;
        throttleController();
        // Both windows load while Drift is on, so the first thing it shows appears at once.
        if (next.phase !== "hidden") {
          yield* ensurePill;
          yield* ensureScreenWindow;
        }
        show();
      }),
    }),
  );

  yield* Effect.acquireRelease(
    Effect.sync(() => {
      Electron.ipcMain.on(DRIFT_OVERLAY_STOP_CHANNEL, (event) => {
        if (pill !== null && event.sender === pill.webContents) tellApp({ kind: "stop" });
      });
      // About 20 a second while Drift listens, straight through to the pill without a reply.
      Electron.ipcMain.on(SET_DRIFT_LEVEL_CHANNEL, (event, level: unknown) => {
        if (event.sender !== controller || typeof level !== "number" || !Number.isFinite(level))
          return;
        if (pill !== null && !pill.isDestroyed() && pill.isVisible())
          pill.webContents.send(DRIFT_OVERLAY_LEVEL_CHANNEL, Math.max(0, Math.min(1, level)));
      });
    }),
    () =>
      Effect.sync(() => {
        Electron.ipcMain.removeAllListeners(DRIFT_OVERLAY_STOP_CHANNEL);
        Electron.ipcMain.removeAllListeners(SET_DRIFT_LEVEL_CHANNEL);
        release();
        if (pill !== null && !pill.isDestroyed()) pill.destroy();
        pill = null;
        if (screenWindow !== null && !screenWindow.isDestroyed()) screenWindow.destroy();
        screenWindow = null;
      }),
  );
});
