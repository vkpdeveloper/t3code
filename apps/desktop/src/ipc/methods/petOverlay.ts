import {
  type DesktopPetOverlayAction,
  type DesktopPetOverlayLayout,
  type DesktopPetOverlaySnapshot,
  DesktopPetOverlaySnapshotSchema,
  type DesktopPetScreenCapture,
} from "@t3tools/contracts/ipc";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Option from "effect/Option";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";
import { msg } from "gt-i18n";

import * as DesktopEnvironment from "../../app/DesktopEnvironment.ts";
import * as DesktopState from "../../app/DesktopState.ts";
import * as DesktopSnapShot from "../../snapShot/DesktopSnapShot.ts";
import * as ElectronApp from "../../electron/ElectronApp.ts";
import { getDesktopUrl } from "../../electron/ElectronProtocol.ts";
import * as ElectronWindow from "../../electron/ElectronWindow.ts";
import { m } from "../../i18n/messages.ts";
import * as DesktopIpc from "../DesktopIpc.ts";
import {
  GET_PET_PERMISSIONS_CHANNEL,
  GET_SYSTEM_IDLE_SECONDS_CHANNEL,
  PET_OVERLAY_ACT_CHANNEL,
  PET_OVERLAY_ACTION_CHANNEL,
  PET_OVERLAY_CARE_CHANNEL,
  PET_OVERLAY_DRAG_CHANNEL,
  PET_OVERLAY_FOLLOW_CHANNEL,
  PET_OVERLAY_LOOK_FAILED_CHANNEL,
  PET_OVERLAY_HIT_RECTS_CHANNEL,
  PET_OVERLAY_INTERACTIVE_CHANNEL,
  PET_OVERLAY_MENU_CHANNEL,
  PET_OVERLAY_RESTORE_CHANNEL,
  PET_OVERLAY_ROAM_CHANNEL,
  PET_OVERLAY_ROOM_CHANNEL,
  PET_OVERLAY_SNAPSHOT_CHANNEL,
  PET_OVERLAY_TYPING_CHANNEL,
  PET_OVERLAY_VISIT_CHANNEL,
  REQUEST_PET_PERMISSION_CHANNEL,
  SET_PET_OVERLAY_CHANNEL,
} from "../channels.ts";
import { MAC_PERMISSION_SETTINGS_URLS } from "../../permissions/MacPermission.ts";
import {
  clampPetAnchor,
  defaultPetAnchor,
  NO_ROOM,
  type PetRoom,
  petBaseSize,
  petSize,
  petWindowPin,
  petWindowSpan,
} from "./petOverlayLayout.ts";
import {
  brightnessSignature,
  followDistance,
  SIGNATURE_SIZE,
  WATCH_AWAY_SECONDS,
  WATCH_CHECK_MS,
  WATCH_START,
  watchStep,
} from "./petWatch.ts";

const Point = Schema.Struct({ x: Schema.Finite, y: Schema.Finite });
const decodePoint = Schema.decodeUnknownOption(Point);
const decodeAction = Schema.decodeUnknownOption(
  Schema.Union([
    Schema.Struct({
      kind: Schema.Literal("open"),
      key: Schema.String,
      messageId: Schema.optionalKey(Schema.String),
    }),
    Schema.Struct({ kind: Schema.Literal("switch"), key: Schema.String }),
    Schema.Struct({ kind: Schema.Literal("reply"), key: Schema.String, text: Schema.String }),
    Schema.Struct({
      kind: Schema.Literal("answer-ok"),
      key: Schema.String,
      cardId: Schema.String,
      approve: Schema.Boolean,
    }),
    Schema.Struct({ kind: Schema.Literal("scale"), scale: Schema.Finite }),
    Schema.Struct({
      kind: Schema.Literals([
        "voice",
        "stop-speaking",
        "dismiss-call",
        "brief-seen",
        "hide",
        "look",
        "watch",
        "open-settings",
      ]),
    }),
  ]),
);
const decodeRoam = Schema.decodeUnknownOption(
  Schema.Struct({ dx: Schema.Finite, ms: Schema.Finite }),
);
const decodeRoom = Schema.decodeUnknownOption(
  Schema.Struct({ width: Schema.Finite, height: Schema.Finite }),
);
const decodeRects = Schema.decodeUnknownOption(
  Schema.Array(
    Schema.Struct({
      x: Schema.Finite,
      y: Schema.Finite,
      width: Schema.Finite,
      height: Schema.Finite,
    }),
  ).check(Schema.isMaxLength(16)),
);

const SIZE_PRESETS = [
  { scale: 0.75, label: () => m(msg({ context: "desktop pet size" })`Small`) },
  { scale: 1, label: () => m(msg({ context: "desktop pet size" })`Medium`) },
  { scale: 1.4, label: () => m(msg({ context: "desktop pet size" })`Large`) },
] as const;
const MAX_STROLL_MS = 20_000;
const STROLL_RANGE = 220;
const ASK_AFTER_LOOK_MS = 15_000;

type Anchor = typeof Point.Type;

/**
 * One bot's pet in an always-on-top window no bigger than the pet and what shows beside it, which
 * only takes clicks on the pet. The app window decides what it shows and runs its voice input;
 * this window holds no connection. A drag moves the window. A stroll widens it to cover both ends
 * while the page glides the pet across, then shrinks it back, so the walk is smooth.
 */
export const installPetOverlay = Effect.fn("desktop.ipc.installPetOverlay")(function* () {
  const ipc = yield* DesktopIpc.DesktopIpc;
  const environment = yield* DesktopEnvironment.DesktopEnvironment;
  const electronWindow = yield* ElectronWindow.ElectronWindow;
  const desktopState = yield* DesktopState.DesktopState;
  const electronApp = yield* ElectronApp.ElectronApp;
  const snapShot = yield* DesktopSnapShot.DesktopSnapShot;
  const runFork = Effect.runForkWith(yield* Effect.context<never>());
  const platform = environment.platform;
  // Linux has no forwarded mouse moves while a window ignores the mouse, so it cuts the
  // window to the pet's shape instead.
  const shaped = platform === "linux";
  let overlay: Electron.BrowserWindow | null = null;
  let shown = false;
  let publisher: Electron.WebContents | null = null;
  let snapshot: DesktopPetOverlaySnapshot | null = null;
  let anchor: Anchor | null = null;
  let drag: { readonly cursor: Anchor; readonly anchor: Anchor } | null = null;
  let roaming: Fiber.Fiber<void> | null = null;
  let stroll: {
    readonly from: Anchor;
    readonly to: Anchor;
    readonly startedAt: number;
    readonly ms: number;
  } | null = null;
  // Where a stroll under way ends, which the window covers too.
  let trail: Anchor | null = null;
  let visiting = false;
  // Where the user last put the pet; its strolls stay near it.
  let home: Anchor | null = null;
  let room: PetRoom = NO_ROOM;
  let lastBounds: Electron.Rectangle | null = null;

  /** Ends a stroll where the pet has got to; the page glides it at an even pace. */
  const stopRoam = () => {
    if (roaming !== null) runFork(Fiber.interrupt(roaming));
    roaming = null;
    if (stroll === null) return;
    const progress = Math.min(1, (performance.now() - stroll.startedAt) / stroll.ms);
    anchor = {
      x: Math.round(stroll.from.x + (stroll.to.x - stroll.from.x) * progress),
      y: stroll.from.y,
    };
    stroll = null;
    trail = null;
  };
  const close = () => {
    syncWatching(false);
    stopRoam();
    drag = null;
    const window = overlay;
    overlay = null;
    shown = false;
    visiting = false;
    room = NO_ROOM;
    lastBounds = null;
    if (window !== null && !window.isDestroyed()) window.destroy();
    // The app window only hid while the pet was out; with the pet gone it comes back.
    runFork(
      Ref.set(desktopState.petOut, false).pipe(
        Effect.andThen(electronWindow.main),
        Effect.flatMap(
          Option.match({
            onNone: () => Effect.void,
            onSome: (main) =>
              main.isDestroyed() || main.isVisible() ? Effect.void : electronWindow.reveal(main),
          }),
        ),
      ),
    );
  };

  /** Places the window for `anchor` on the display it is on, and tells the page. */
  const place = (send: boolean) => {
    const window = overlay;
    if (window === null || window.isDestroyed() || snapshot === null) return;
    const near = anchor ?? Electron.screen.getCursorScreenPoint();
    const workArea = Electron.screen.getDisplayNearestPoint(near).workArea;
    const baseSize = petBaseSize(workArea);
    const size = petSize(baseSize, snapshot.scale);
    anchor = clampPetAnchor(anchor ?? defaultPetAnchor(workArea, size), workArea, size);
    const { bounds, petLeft, petTop, below, visitFrom } = petWindowSpan(
      anchor,
      trail,
      workArea,
      size,
      room,
      visiting,
    );
    const pin = petWindowPin(lastBounds, bounds);
    lastBounds = bounds;
    window.setBounds(bounds);
    // A window stretched to the screen edge moves the pet inside it, so the page hears every move.
    if ((!send && !visiting) || window.webContents.isLoadingMainFrame()) return;
    const travel = stroll === null ? null : { dx: stroll.to.x - stroll.from.x, ms: stroll.ms };
    const layout: DesktopPetOverlayLayout = {
      size,
      baseSize,
      width: bounds.width,
      height: bounds.height,
      petLeft,
      petTop,
      pin,
      below,
      anchor,
      visitFrom,
      travel,
      canSee: canSee(),
    };
    window.webContents.send(PET_OVERLAY_SNAPSHOT_CHANNEL, { snapshot, layout });
  };

  const tellApp = (action: DesktopPetOverlayAction) => {
    if (publisher !== null && !publisher.isDestroyed()) {
      publisher.send(PET_OVERLAY_ACTION_CHANNEL, action);
    }
  };
  const tellPet = (channel: string, value: unknown) => {
    if (overlay !== null && !overlay.isDestroyed()) overlay.webContents.send(channel, value);
  };

  /** Whether the pet can look at the user's windows here: granted on macOS, always on Windows. */
  const canSee = () =>
    platform === "darwin"
      ? Electron.systemPreferences.getMediaAccessStatus("screen") === "granted"
      : platform === "win32";
  const noAccessMessage = () =>
    platform === "linux"
      ? m(msg("I can't see your screen on Linux yet."))
      : m(msg("Let me see your screen in Settings, under Desktop pet."));

  /** Sends what the pet saw to the app window as a JPEG. */
  const tellSeen = (
    trigger: DesktopPetScreenCapture["trigger"],
    seen: DesktopSnapShot.DesktopSnapShotScreenPeek,
  ) => {
    const jpeg = Electron.nativeImage.createFromBuffer(seen.png).toJPEG(72);
    tellApp({
      kind: "screen",
      capture: {
        trigger,
        dataUrl: `data:image/jpeg;base64,${jpeg.toString("base64")}`,
        mimeType: "image/jpeg",
        sizeBytes: jpeg.byteLength,
        appName: seen.appName,
        windowTitle: seen.windowTitle,
        accessibleText: seen.accessibleText ?? null,
      },
    });
  };

  // A look takes the whole screen under the pet, so it works whatever app or Space the user is in;
  // the pet steps out of the picture for it.
  const peekUnderPet = Effect.suspend(() =>
    snapShot.peekScreen({
      displayId: Electron.screen.getDisplayNearestPoint(
        anchor ?? Electron.screen.getCursorScreenPoint(),
      ).id,
      maxSize: { width: 1920, height: 1200 },
      hide: overlay,
    }),
  );
  let lookedAtMs = Number.NEGATIVE_INFINITY;
  const lookForUser = Effect.gen(function* () {
    if (!canSee()) {
      tellPet(PET_OVERLAY_LOOK_FAILED_CHANNEL, noAccessMessage());
      return;
    }
    yield* peekUnderPet.pipe(
      Effect.map((seen) => {
        lookedAtMs = performance.now();
        tellSeen("click", seen);
      }),
      Effect.catch((error) => {
        tellPet(
          PET_OVERLAY_LOOK_FAILED_CHANNEL,
          m(msg("I couldn't take a picture of your screen.")),
        );
        return Effect.logWarning("the desktop pet could not look at the screen", {
          message: error.message,
        });
      }),
    );
  });
  // Talking to the pet sends what the user is looking at with their words. It stays quiet without
  // screen access or when the grab fails, and skips the picture right after a look already sent one.
  const lookForAsk = Effect.suspend(() => {
    if (!canSee() || performance.now() - lookedAtMs < ASK_AFTER_LOOK_MS) return Effect.void;
    return peekUnderPet.pipe(
      Effect.map((seen) => tellSeen("ask", seen)),
      Effect.catch((error) =>
        Effect.logWarning("the desktop pet could not see the screen for a question", {
          message: error.message,
        }),
      ),
    );
  });

  // While the pet watches, a tiny capture every few seconds tells whether the user's window
  // changed; a full look follows once it settles, at most every 45 s, never while they are away.
  // Watching stays on the window, not the screen: it follows the window, skips T3 Code's own, and
  // never blinks the pet out of the picture every few seconds.
  let watching: Fiber.Fiber<void> | null = null;
  const glance = snapShot.peek({ maxSize: { width: 1440, height: 1000 }, withText: true }).pipe(
    Effect.map((seen) => {
      if (seen !== null) tellSeen("change", seen);
    }),
    Effect.ignore,
  );
  const watchLoop = Effect.gen(function* () {
    if (!canSee()) {
      tellPet(PET_OVERLAY_LOOK_FAILED_CHANNEL, noAccessMessage());
      return;
    }
    let progress = WATCH_START;
    while (true) {
      yield* Effect.sleep(WATCH_CHECK_MS);
      if (Electron.powerMonitor.getSystemIdleTime() >= WATCH_AWAY_SECONDS) continue;
      const small = yield* snapShot
        .peek({ maxSize: { width: 320, height: 200 }, withText: false })
        .pipe(Effect.orElseSucceed(() => null));
      if (small === null) continue;
      const bitmap = Electron.nativeImage
        .createFromBuffer(small.png)
        .resize(SIGNATURE_SIZE)
        .toBitmap();
      const step = watchStep(progress, {
        windowKey: small.windowKey,
        signature: brightnessSignature(bitmap),
        nowMs: performance.now(),
      });
      progress = step.progress;
      if (step.movedWindow) follow(small.bounds);
      if (step.look) yield* glance;
    }
  });
  const syncWatching = (want: boolean) => {
    if (want && watching === null) watching = runFork(watchLoop);
    if (!want && watching !== null) {
      runFork(Fiber.interrupt(watching));
      watching = null;
    }
  };

  /** Walks the pet over to sit by the user's window, when it is far and the pet is free. */
  const follow = (window: Electron.Rectangle) => {
    if (anchor === null || drag !== null || stroll !== null || snapshot === null) return;
    const workArea = Electron.screen.getDisplayNearestPoint(anchor).workArea;
    const dx = followDistance({
      petX: anchor.x,
      petSize: petSize(petBaseSize(workArea), snapshot.scale),
      window,
      workArea,
    });
    if (dx !== 0) tellPet(PET_OVERLAY_FOLLOW_CHANNEL, dx);
  };

  /**
   * A pet dropped on the app window asks the app what is under it; a thread row there goes to the
   * bot to watch. Wherever it lands, the pet stays: the user puts it where they want it.
   */
  const dropOnApp = (cursor: Anchor) =>
    electronWindow.main.pipe(
      Effect.map((main) => {
        if (Option.isNone(main)) return;
        const window = main.value;
        if (window.isDestroyed() || !window.isVisible() || window.isMinimized()) return;
        const content = window.getContentBounds();
        const inside =
          cursor.x >= content.x &&
          cursor.x < content.x + content.width &&
          cursor.y >= content.y &&
          cursor.y < content.y + content.height;
        if (!inside) return;
        tellApp({
          kind: "drop",
          x: cursor.x - content.x,
          y: cursor.y - content.y,
          width: content.width,
        });
      }),
    );

  const act = (action: DesktopPetOverlayAction) => {
    if (action.kind === "look") {
      runFork(lookForUser);
      return;
    }
    tellApp(action);
    // The same action stops listening; only the one that starts it takes a picture.
    if (action.kind === "voice" && snapshot?.voice === "idle") runFork(lookForAsk);
    if (action.kind !== "open" && action.kind !== "open-settings") return;
    runFork(
      electronWindow.main.pipe(
        Effect.flatMap(
          Option.match({
            onNone: () => Effect.void,
            onSome: (main) => electronWindow.reveal(main),
          }),
        ),
      ),
    );
  };

  const ensureOverlay = Effect.gen(function* () {
    if (overlay !== null && !overlay.isDestroyed()) return overlay;
    const window = yield* electronWindow.create(
      {
        width: 320,
        height: 300,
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
        // The pet takes focus from the app the user is in only while its reply field is open.
        focusable: false,
        alwaysOnTop: true,
        ...(platform === "darwin" ? { type: "panel" as const } : {}),
        webPreferences: {
          preload: environment.path.join(environment.dirname, "pet-overlay-preload.cjs"),
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
        },
      },
      { auxiliary: true },
    );
    window.setAlwaysOnTop(true, platform === "darwin" ? "floating" : "normal");
    if (platform === "darwin") {
      // Stays out of full-screen apps, such as a presentation or a shared screen.
      window.setVisibleOnAllWorkspaces(true, {
        visibleOnFullScreen: false,
        // Electron's temporary UIElement transformation would remove the app from the Dock.
        skipTransformProcessType: true,
      });
    }
    if (!shaped) window.setIgnoreMouseEvents(true, { forward: true });
    const refit = () => place(true);
    Electron.screen.on("display-metrics-changed", refit);
    Electron.screen.on("display-removed", refit);
    window.on("closed", () => {
      Electron.screen.off("display-metrics-changed", refit);
      Electron.screen.off("display-removed", refit);
      if (overlay === window) {
        overlay = null;
        shown = false;
        visiting = false;
        stopRoam();
      }
    });
    window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    window.webContents.on("will-navigate", (event) => event.preventDefault());
    window.webContents.on("did-finish-load", () => place(true));
    overlay = window;
    void window
      .loadURL(new URL("pets-overlay.html", getDesktopUrl(environment.isDevelopment)).href)
      .catch(() => undefined);
    return window;
  });

  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: SET_PET_OVERLAY_CHANNEL,
      payload: DesktopPetOverlaySnapshotSchema,
      result: Schema.Void,
      handler: Effect.fn("desktop.petOverlay.publish")(
        function* (input, event) {
          const sender =
            event === undefined ? undefined : Electron.webContents.fromId(event.sender.id);
          if (sender !== undefined && sender !== publisher) {
            publisher = sender;
            sender.once("destroyed", () => {
              if (publisher !== sender) return;
              publisher = null;
              close();
            });
          }
          snapshot = input;
          if (input.pet === null) {
            close();
            return;
          }
          yield* ensureOverlay;
          place(true);
          syncWatching(input.pet.watching === true);
        },
        Effect.catch((error) =>
          Effect.logWarning("could not show the desktop pet", { message: error.message }),
        ),
      ),
    }),
  );

  // The app window holds the morning brief until the user is back at the computer.
  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: GET_SYSTEM_IDLE_SECONDS_CHANNEL,
      payload: Schema.Undefined,
      result: Schema.Number,
      handler: () => Effect.sync(() => Electron.powerMonitor.getSystemIdleTime()),
    }),
  );

  // What the pet may do here, shown and granted in Settings. Only macOS asks for screen and
  // accessibility access; Windows has nothing to grant, and Linux cannot look quietly yet.
  const petPermissions = () => {
    const mac = platform === "darwin";
    return {
      screenSupported: mac || platform === "win32",
      screenRecording: canSee(),
      accessibility: mac ? Electron.systemPreferences.isTrustedAccessibilityClient(false) : true,
      microphone:
        mac || platform === "win32"
          ? Electron.systemPreferences.getMediaAccessStatus("microphone") === "granted"
          : true,
    };
  };
  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: GET_PET_PERMISSIONS_CHANNEL,
      payload: Schema.Undefined,
      result: Schema.Struct({
        screenSupported: Schema.Boolean,
        screenRecording: Schema.Boolean,
        accessibility: Schema.Boolean,
        microphone: Schema.Boolean,
      }),
      handler: () => Effect.sync(petPermissions),
    }),
  );
  yield* ipc.handle(
    DesktopIpc.makeIpcMethod({
      channel: REQUEST_PET_PERMISSION_CHANNEL,
      payload: Schema.Literals(["screen-recording", "accessibility", "microphone"]),
      result: Schema.Void,
      handler: Effect.fn("desktop.petOverlay.requestPermission")(function* (permission) {
        if (platform !== "darwin") return;
        const openSettings = (url: string) =>
          Effect.promise(() => Electron.shell.openExternal(url).catch(() => undefined));
        if (permission === "screen-recording") {
          // The first ask adds T3 Code to the list; after that the system only offers Settings.
          yield* snapShot.requestPermissions(false);
        } else if (permission === "accessibility") {
          if (!Electron.systemPreferences.isTrustedAccessibilityClient(true)) {
            yield* openSettings(MAC_PERMISSION_SETTINGS_URLS.accessibility);
          }
        } else if (
          Electron.systemPreferences.getMediaAccessStatus("microphone") === "not-determined"
        ) {
          yield* Effect.promise(() => Electron.systemPreferences.askForMediaAccess("microphone"));
        } else {
          yield* openSettings(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
          );
        }
        // A pet already out learns what it may do now.
        place(true);
      }),
    }),
  );

  const petMenu = (window: Electron.BrowserWindow) => {
    const current = snapshot;
    if (current?.pet == null) return;
    const key = current.pet.key;
    Electron.Menu.buildFromTemplate([
      {
        label: m(msg("Switch Pet")),
        submenu: current.bots.map((bot) => ({
          label: bot.label.replaceAll("&", "&&"),
          type: "radio" as const,
          checked: bot.key === key,
          click: () => act({ kind: "switch", key: bot.key }),
        })),
      },
      { label: m(msg("Open Chat")), click: () => act({ kind: "open", key }) },
      // Looking needs screen access; without it the menu offers the settings that grant it.
      ...(canSee()
        ? [
            { label: m(msg("Look at My Screen")), click: () => act({ kind: "look" }) },
            {
              label:
                current.pet.watching === true
                  ? m(msg("Stop Watching My Screen"))
                  : m(msg("Watch My Screen")),
              click: () => act({ kind: "watch" }),
            },
          ]
        : platform === "linux"
          ? []
          : [
              {
                label: m(msg("Let It See My Screen…")),
                click: () => act({ kind: "open-settings" }),
              },
            ]),
      { type: "separator" },
      {
        label: m(msg({ context: "give a desktop pet a treat" })`Feed`),
        click: () => window.webContents.send(PET_OVERLAY_CARE_CHANNEL, "feed"),
      },
      {
        label: m(msg({ context: "stroke a desktop pet" })`Pet`),
        click: () => window.webContents.send(PET_OVERLAY_CARE_CHANNEL, "pet"),
      },
      {
        label: m(msg({ context: "desktop pet size menu" })`Size`),
        submenu: SIZE_PRESETS.map((preset) => ({
          label: preset.label(),
          type: "radio" as const,
          checked: Math.abs(current.scale - preset.scale) < 0.01,
          click: () => act({ kind: "scale", scale: preset.scale }),
        })),
      },
      { type: "separator" },
      { label: m(msg("Hide Pet")), click: () => act({ kind: "hide" }) },
      // With the pet out, closing the app window only hides it, so quitting lives here too.
      { label: m(msg("Quit T3 Code")), click: () => runFork(electronApp.quit) },
    ]).popup({ window });
  };

  const fromOverlay = (event: Electron.IpcMainEvent) =>
    overlay !== null &&
    !overlay.isDestroyed() &&
    event.sender === overlay.webContents &&
    event.senderFrame === overlay.webContents.mainFrame;
  const listeners: ReadonlyArray<readonly [string, (raw: unknown) => void]> = [
    [PET_OVERLAY_ACT_CHANNEL, (raw) => Option.map(decodeAction(raw), act)],
    [
      PET_OVERLAY_RESTORE_CHANNEL,
      (raw) =>
        Option.map(decodePoint(raw), (point) => {
          stopRoam();
          trail = null;
          anchor = point;
          home = point;
          place(true);
        }),
    ],
    [
      PET_OVERLAY_DRAG_CHANNEL,
      (raw) => {
        const cursor = Electron.screen.getCursorScreenPoint();
        if (raw === "start" && anchor !== null) {
          stopRoam();
          trail = null;
          drag = { cursor, anchor };
          // The page hears the pet's spot in the narrower window before the window follows the cursor.
          place(true);
        } else if (drag !== null && (raw === "move" || raw === "end")) {
          anchor = {
            x: drag.anchor.x + cursor.x - drag.cursor.x,
            y: drag.anchor.y + cursor.y - drag.cursor.y,
          };
          if (raw === "end") drag = null;
          // The page hears the new layout at the end, or when the display changes its size.
          place(raw === "end");
          if (raw === "end") {
            home = anchor;
            runFork(dropOnApp(cursor));
          }
        }
      },
    ],
    [
      PET_OVERLAY_ROAM_CHANNEL,
      (raw) =>
        Option.map(decodeRoam(raw), (move) => {
          if (anchor === null || drag !== null || snapshot === null) return;
          stopRoam();
          const workArea = Electron.screen.getDisplayNearestPoint(anchor).workArea;
          const size = petSize(petBaseSize(workArea), snapshot.scale);
          const from = clampPetAnchor(anchor, workArea, size);
          // A stroll stays within reach of where the user put the pet.
          const near = home ?? from;
          const x = Math.min(
            Math.max(from.x + move.dx, near.x - STROLL_RANGE),
            near.x + STROLL_RANGE,
          );
          const to = clampPetAnchor({ x, y: from.y }, workArea, size);
          const wanted = Math.abs(move.dx);
          const going = Math.abs(to.x - from.x);
          if (wanted === 0 || going < 1) return;
          // Kept at the asked pace when the screen edge cuts the stroll short.
          const ms = Math.max(1, Math.round(Math.min(move.ms, MAX_STROLL_MS) * (going / wanted)));
          anchor = from;
          trail = to;
          stroll = { from, to, startedAt: performance.now(), ms };
          place(true);
          roaming = runFork(
            Effect.sleep(ms).pipe(
              Effect.andThen(
                Effect.sync(() => {
                  roaming = null;
                  stroll = null;
                  anchor = to;
                  trail = null;
                  place(true);
                }),
              ),
            ),
          );
        }),
    ],
    [
      PET_OVERLAY_ROOM_CHANNEL,
      (raw) =>
        Option.map(decodeRoom(raw), (next) => {
          const width = Math.max(0, Math.ceil(next.width));
          const height = Math.max(0, Math.ceil(next.height));
          if (width === room.width && height === room.height) return;
          room = { width, height };
          place(true);
        }),
    ],
    [
      PET_OVERLAY_VISIT_CHANNEL,
      (raw) => {
        if (typeof raw !== "boolean" || raw === visiting) return;
        visiting = raw;
        place(true);
      },
    ],
    [
      PET_OVERLAY_TYPING_CHANNEL,
      (raw) => {
        const window = overlay;
        if (window === null || window.isDestroyed() || typeof raw !== "boolean") return;
        if (raw) {
          window.setFocusable(true);
          // On Windows a focusable window gets a taskbar button.
          window.setSkipTaskbar(true);
          window.focus();
          window.webContents.focus();
          return;
        }
        window.blur();
        window.setFocusable(false);
        // On macOS giving the keyboard back also sends the window behind the others.
        if (platform === "darwin" && shown) window.showInactive();
      },
    ],
    [
      PET_OVERLAY_INTERACTIVE_CHANNEL,
      (raw) => {
        if (!shaped && typeof raw === "boolean") {
          overlay?.setIgnoreMouseEvents(!raw, { forward: true });
        }
      },
    ],
    [
      PET_OVERLAY_HIT_RECTS_CHANNEL,
      (raw) => {
        const window = overlay;
        if (window === null) return;
        Option.map(decodeRects(raw), (rects) => {
          if (shaped) {
            window.setShape(
              rects.map((rect) => ({
                x: Math.round(rect.x),
                y: Math.round(rect.y),
                width: Math.max(1, Math.round(rect.width)),
                height: Math.max(1, Math.round(rect.height)),
              })),
            );
          }
          // Shown once the page has drawn the pet in place, so it never flashes empty.
          if (!shown) {
            shown = true;
            runFork(Ref.set(desktopState.petOut, true));
            window.showInactive();
          }
        });
      },
    ],
    [
      PET_OVERLAY_MENU_CHANNEL,
      (raw) => {
        const window = overlay;
        if (window === null) return;
        if (raw === "pet") petMenu(window);
        else if (raw === "call") {
          Electron.Menu.buildFromTemplate([
            { label: m(msg("Stop Waiting")), click: () => act({ kind: "dismiss-call" }) },
          ]).popup({ window });
        }
      },
    ],
  ];
  yield* Effect.acquireRelease(
    Effect.sync(() => {
      for (const [channel, listener] of listeners) {
        Electron.ipcMain.on(channel, (event, raw: unknown) => {
          if (fromOverlay(event)) listener(raw);
        });
      }
    }),
    () =>
      Effect.sync(() => {
        for (const [channel] of listeners) Electron.ipcMain.removeAllListeners(channel);
        close();
      }),
  );
});
