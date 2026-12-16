import {
  type DriftAction,
  type DriftOverlayState,
  DriftOverlayStateSchema,
  SnapShotKeyChord,
} from "@t3tools/contracts";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";

import * as DesktopEnvironment from "../../app/DesktopEnvironment.ts";
import * as DesktopState from "../../app/DesktopState.ts";
import { getDesktopUrl } from "../../electron/ElectronProtocol.ts";
import * as ElectronWindow from "../../electron/ElectronWindow.ts";
import * as DesktopSnapShot from "../../snapShot/DesktopSnapShot.ts";
import { toElectronAccelerator } from "../../snapShot/snapShot.ts";
import * as DesktopIpc from "../DesktopIpc.ts";
import {
  DRIFT_ACTION_CHANNEL,
  DRIFT_OVERLAY_STATE_CHANNEL,
  DRIFT_OVERLAY_STOP_CHANNEL,
  SET_DRIFT_OVERLAY_CHANNEL,
  SET_DRIFT_SHORTCUT_CHANNEL,
} from "../channels.ts";

const HIDDEN: DriftOverlayState = { phase: "hidden", error: null };
const PILL_SIZE = { width: 220, height: 96 };
// A held shortcut repeats on X11, which would start and stop listening many times a second.
const KEY_REPEAT_MS = 400;

/**
 * Drift: a global shortcut tells the app window to listen, and a small pill near the top of the
 * screen shows it is listening or working, with a stop button. The app window owns the voice
 * input and the request; this process owns the shortcut, the pill and the screenshot taken as the
 * user starts talking.
 */
export const installDrift = Effect.fn("desktop.ipc.installDrift")(function* () {
  const ipc = yield* DesktopIpc.DesktopIpc;
  const environment = yield* DesktopEnvironment.DesktopEnvironment;
  const electronWindow = yield* ElectronWindow.ElectronWindow;
  const desktopState = yield* DesktopState.DesktopState;
  const snapShot = yield* DesktopSnapShot.DesktopSnapShot;
  const runFork = Effect.runForkWith(yield* Effect.context<never>());
  const platform = environment.platform;
  // The window that runs Drift: the one that registered the shortcut.
  let controller: Electron.WebContents | null = null;
  let accelerator: string | null = null;
  let pill: Electron.BrowserWindow | null = null;
  let state = HIDDEN;

  const tellApp = (action: DriftAction) => {
    if (controller !== null && !controller.isDestroyed())
      controller.send(DRIFT_ACTION_CHANNEL, action);
  };

  /** Granted on macOS, always on Windows; Linux has no screen capture here yet. */
  const canSee = () =>
    platform === "darwin"
      ? Electron.systemPreferences.getMediaAccessStatus("screen") === "granted"
      : platform === "win32";

  // The screen the user is looking at as they start, so the agent needs no first look of its own.
  const sendScreen = Effect.suspend(() =>
    snapShot.peekScreen({
      displayId: Electron.screen.getDisplayNearestPoint(Electron.screen.getCursorScreenPoint()).id,
      maxSize: { width: 1920, height: 1200 },
      hide: pill,
    }),
  ).pipe(
    Effect.map((seen) => {
      const jpeg = Electron.nativeImage.createFromBuffer(seen.png).toJPEG(72);
      tellApp({
        kind: "screen",
        dataUrl: `data:image/jpeg;base64,${jpeg.toString("base64")}`,
        mimeType: "image/jpeg",
        sizeBytes: jpeg.byteLength,
      });
    }),
    Effect.catch((error) =>
      Effect.logWarning("Drift could not take a screenshot", { message: error.message }),
    ),
  );

  let lastPressMs = Number.NEGATIVE_INFINITY;
  const onShortcut = () => {
    const now = performance.now();
    const repeat = now - lastPressMs < KEY_REPEAT_MS;
    lastPressMs = now;
    if (repeat) return;
    const starting = state.phase !== "listening";
    tellApp({ kind: "toggle" });
    if (starting && canSee()) runFork(sendScreen);
  };

  const release = () => {
    if (accelerator !== null) Electron.globalShortcut.unregister(accelerator);
    accelerator = null;
    runFork(Ref.set(desktopState.driftOn, false));
  };

  const ensurePill = Effect.gen(function* () {
    if (pill !== null && !pill.isDestroyed()) return pill;
    const window = yield* electronWindow.create(
      {
        ...PILL_SIZE,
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
        // Its stop button takes a click without taking focus from the app the user is in.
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
    window.on("closed", () => {
      if (pill === window) pill = null;
    });
    window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    window.webContents.on("will-navigate", (event) => event.preventDefault());
    window.webContents.on("did-finish-load", () => show());
    pill = window;
    void window
      .loadURL(new URL("drift-overlay.html", getDesktopUrl(environment.isDevelopment)).href)
      .catch(() => undefined);
    return window;
  });

  /** Puts the pill where the user is, with the latest state, or takes it away. */
  const show = () => {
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
        if (next.phase !== "hidden") yield* ensurePill;
        show();
      }),
    }),
  );

  yield* Effect.acquireRelease(
    Effect.sync(() => {
      Electron.ipcMain.on(DRIFT_OVERLAY_STOP_CHANNEL, (event) => {
        if (pill !== null && event.sender === pill.webContents) tellApp({ kind: "stop" });
      });
    }),
    () =>
      Effect.sync(() => {
        Electron.ipcMain.removeAllListeners(DRIFT_OVERLAY_STOP_CHANNEL);
        release();
        if (pill !== null && !pill.isDestroyed()) pill.destroy();
        pill = null;
      }),
  );
});
