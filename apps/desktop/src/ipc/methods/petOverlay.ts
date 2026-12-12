import {
  type DesktopPetOverlayAction,
  type DesktopPetOverlayLayout,
  type DesktopPetOverlaySnapshot,
  DesktopPetOverlaySnapshotSchema,
} from "@t3tools/contracts";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";
import { msg } from "gt-i18n";

import * as DesktopEnvironment from "../../app/DesktopEnvironment.ts";
import { getDesktopUrl } from "../../electron/ElectronProtocol.ts";
import * as ElectronWindow from "../../electron/ElectronWindow.ts";
import { m } from "../../i18n/messages.ts";
import * as DesktopIpc from "../DesktopIpc.ts";
import {
  GET_SYSTEM_IDLE_SECONDS_CHANNEL,
  PET_OVERLAY_ACT_CHANNEL,
  PET_OVERLAY_ACTION_CHANNEL,
  PET_OVERLAY_CARE_CHANNEL,
  PET_OVERLAY_DRAG_CHANNEL,
  PET_OVERLAY_HIT_RECTS_CHANNEL,
  PET_OVERLAY_INTERACTIVE_CHANNEL,
  PET_OVERLAY_MENU_CHANNEL,
  PET_OVERLAY_RESTORE_CHANNEL,
  PET_OVERLAY_ROAM_CHANNEL,
  PET_OVERLAY_ROOM_CHANNEL,
  PET_OVERLAY_SNAPSHOT_CHANNEL,
  PET_OVERLAY_VISIT_CHANNEL,
  SET_PET_OVERLAY_CHANNEL,
} from "../channels.ts";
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
    Schema.Struct({ kind: Schema.Literal("scale"), scale: Schema.Finite }),
    Schema.Struct({
      kind: Schema.Literals(["voice", "stop-speaking", "dismiss-call", "brief-seen", "hide"]),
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
    stopRoam();
    drag = null;
    const window = overlay;
    overlay = null;
    shown = false;
    visiting = false;
    room = NO_ROOM;
    lastBounds = null;
    if (window !== null && !window.isDestroyed()) window.destroy();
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
    };
    window.webContents.send(PET_OVERLAY_SNAPSHOT_CHANNEL, { snapshot, layout });
  };

  const tellApp = (action: DesktopPetOverlayAction) => {
    if (publisher !== null && !publisher.isDestroyed()) {
      publisher.send(PET_OVERLAY_ACTION_CHANNEL, action);
    }
  };
  const act = (action: DesktopPetOverlayAction) => {
    tellApp(action);
    if (action.kind !== "open") return;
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
        // The pet never takes focus from the app the user is in.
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
          const to = clampPetAnchor({ x: from.x + move.dx, y: from.y }, workArea, size);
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
