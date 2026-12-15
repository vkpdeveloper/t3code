import * as NodeModule from "node:module";
import * as NodeReadline from "node:readline";

import type * as Xa11y from "@crowecawcaw/xa11y";
import { ComputerUseError } from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { encode as encodeJpeg } from "jpeg-js";
import type {
  ComputerUseActInput,
  ComputerUseApp,
  ComputerUseAppsInput,
  ComputerUseErrorReason,
  ComputerUsePermission,
  ComputerUseResponsibleApp,
  ComputerUseSnapshotInput,
  ComputerUseSnapshotResult,
  ComputerUseStatus,
} from "@t3tools/contracts";

import { clip, describeChanges, read, readView, renderView, type View } from "./computerUseTree.ts";
import { readResponsibleAppSync } from "./responsibleApp.ts";

/** Refs belong to the thread that took the snapshot, so threads on one app never share them. */
type ThreadScoped = { readonly threadId: string };

export type ComputerUseWorkerRequest = { readonly id: number } & (
  | { readonly method: "apps"; readonly params: ComputerUseAppsInput }
  | {
      readonly method: "snapshot";
      readonly params: ComputerUseSnapshotInput & ThreadScoped & { readonly maxImageSide: number };
    }
  | { readonly method: "act"; readonly params: ComputerUseActInput & ThreadScoped }
  | {
      readonly method: "permissions";
      /** `ask` prompts first, which lists the app that started T3 Code in System Settings. */
      readonly params: { readonly ask?: ComputerUsePermission };
    }
);

export type ComputerUseWorkerReply =
  | { readonly id: number; readonly ok: true; readonly result: unknown }
  | {
      readonly id: number;
      readonly ok: false;
      readonly reason: ComputerUseErrorReason;
      readonly detail: string;
    };

type Library = typeof Xa11y;
type App = Xa11y.App;
type Element = Xa11y.Element;
type Screenshot = Xa11y.Screenshot;
type KeyModifier = NonNullable<ComputerUseActInput["modifiers"]>[number];

const isComputerUseError = Schema.is(ComputerUseError);

const refuse = (reason: ComputerUseErrorReason, detail: string) =>
  new ComputerUseError({ reason, detail });

// Each state holds element handles and a screenshot; the oldest go once a busy worker keeps many.
const MAX_STATES = 24;
const JPEG_QUALITY = 70;
// Most apps redraw within this after an action; slower ones need a `wait`.
const SETTLE_MS = 200;
const WAIT_SECONDS = 10;
// Leaves room under the server's 30 second deadline to read the window afterwards.
const MAX_WAIT_SECONDS = 20;
// Electron apps build their accessibility tree only once asked; the first read waits this long.
const ELECTRON_WARMUP_MS = 400;
const ACTION_METHODS = {
  press: "press",
  focus: "focus",
  show_menu: "showMenu",
  expand: "expand",
  collapse: "collapse",
  toggle: "toggle",
  select: "select",
  increment: "increment",
  decrement: "decrement",
  scroll_into_view: "scrollIntoView",
} as const satisfies Record<string, keyof Element>;
// Real input waits until the user has left the mouse and keyboard alone this long.
const USER_PAUSE_MS = 1_500;
const USER_WAIT_MS = 5_000;
// After a thread uses the real mouse or keyboard, other threads' real input waits this long.
const DRIVER_HOLD_MS = 15_000;
// One scroll step moves about one wheel line.
const LINE_PIXELS = 40;
const SCROLL_AREA_ROLES = new Set(["AXScrollArea", "scroll pane"]);
const MAX_SCROLL_ANCESTORS = 8;

interface AppState {
  readonly app: ComputerUseApp;
  readonly handle: App;
  readonly window: Element;
  /** The app's window titles when last read, to spot one an action opens. */
  titles: ReadonlyArray<string>;
  /** The elements and refs of the last read; absent until this thread snapshots the app. */
  view: View | undefined;
  /** Maps screenshot pixels back to the desktop; absent when the capture failed. */
  readonly shot: Screenshot | undefined;
}

const describe = (element: Element) => {
  const name = clip(read(() => element.name, null));
  return name
    ? `${read(() => element.role, "element")} "${name}"`
    : read(() => element.role, "element");
};

type MacPermissions = () => Pick<ComputerUseStatus, "accessibility" | "screenRecording">;

const NO_MAC_PERMISSIONS: MacPermissions = () => ({ accessibility: null, screenRecording: null });

/** Reads this process's TCC grants, which macOS attributes to the app that started T3 Code. */
function macPermissionReader(load: (name: string) => unknown): MacPermissions {
  try {
    const koffi = load("koffi") as typeof import("koffi");
    const frameworks = "/System/Library/Frameworks";
    const trusted = koffi
      .load(`${frameworks}/ApplicationServices.framework/ApplicationServices`)
      .func("bool AXIsProcessTrusted()");
    const screen = koffi
      .load(`${frameworks}/CoreGraphics.framework/CoreGraphics`)
      .func("bool CGPreflightScreenCaptureAccess()");
    return () => ({
      accessibility: Boolean(trusted()),
      screenRecording: Boolean(screen()),
    });
  } catch {
    return NO_MAC_PERMISSIONS;
  }
}

/** Asks macOS for a permission. A first ask adds the app that started T3 Code to its list. */
function macPermissionAsker(
  load: (name: string) => unknown,
): (permission: ComputerUsePermission) => void {
  try {
    const koffi = load("koffi") as typeof import("koffi");
    const frameworks = "/System/Library/Frameworks";
    const services = koffi.load(`${frameworks}/ApplicationServices.framework/ApplicationServices`);
    const foundation = koffi.load(`${frameworks}/CoreFoundation.framework/CoreFoundation`);
    const trustedWithOptions = services.func("bool AXIsProcessTrustedWithOptions(void *options)");
    const createDictionary = foundation.func(
      "void *CFDictionaryCreate(void *allocator, _In_ void **keys, _In_ void **values, long count, void *keyCallBacks, void *valueCallBacks)",
    );
    const release = foundation.func("void CFRelease(void *object)");
    const requestScreen = koffi
      .load(`${frameworks}/CoreGraphics.framework/CoreGraphics`)
      .func("bool CGRequestScreenCaptureAccess()");
    const promptKey: unknown = koffi.decode(
      services.symbol("kAXTrustedCheckOptionPrompt"),
      "void *",
    );
    const booleanTrue: unknown = koffi.decode(foundation.symbol("kCFBooleanTrue"), "void *");
    const keyCallBacks: unknown = foundation.symbol("kCFTypeDictionaryKeyCallBacks");
    const valueCallBacks: unknown = foundation.symbol("kCFTypeDictionaryValueCallBacks");
    return (permission) => {
      try {
        if (permission === "screen-recording") {
          requestScreen();
          return;
        }
        const options: unknown = createDictionary(
          null,
          [promptKey],
          [booleanTrue],
          1,
          keyCallBacks,
          valueCallBacks,
        );
        if (!options) return;
        try {
          trustedWithOptions(options);
        } finally {
          release(options);
        }
      } catch {
        // Opening System Settings still lets the user add the app by hand.
      }
    };
  } catch {
    return () => {};
  }
}

/** Native macOS calls. Every call fails soft, and the worker then does what it does elsewhere. */
interface MacNative {
  /** Seconds since the user last used a mouse, trackpad or keyboard; null when unknown. */
  readonly idleSeconds: () => number | null;
  /** These post keys to one app's process without activating it; false when they could not. */
  readonly typeText: (pid: number, text: string) => boolean;
  readonly pressKey: (pid: number, key: string, modifiers: ReadonlyArray<KeyModifier>) => boolean;
  /** Asks an Electron app for its full accessibility tree; true when the app took it. */
  readonly exposeAccessibility: (pid: number) => boolean;
}

const NO_MAC_NATIVE: MacNative = {
  idleSeconds: () => null,
  typeText: () => false,
  pressKey: () => false,
  exposeAccessibility: () => false,
};

interface Clock {
  readonly now: () => number;
  readonly sleep: (ms: number) => Promise<void>;
}

// oxlint-disable effecttsgo/global-date, effecttsgo/global-timers -- this worker runs in its own process, outside any Effect runtime.
const SYSTEM_CLOCK: Clock = {
  now: () => Date.now(),
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
};
// oxlint-enable effecttsgo/global-date, effecttsgo/global-timers

// HIToolbox virtual key codes for the key names xa11y's InputSim accepts.
const MAC_KEY_CODES = new Map(
  Object.entries({
    Enter: 0x24,
    Return: 0x24,
    Tab: 0x30,
    Space: 0x31,
    Backspace: 0x33,
    Escape: 0x35,
    Esc: 0x35,
    Delete: 0x75,
    Insert: 0x72,
    Home: 0x73,
    End: 0x77,
    PageUp: 0x74,
    PageDown: 0x79,
    ArrowLeft: 0x7b,
    Left: 0x7b,
    ArrowRight: 0x7c,
    Right: 0x7c,
    ArrowDown: 0x7d,
    Down: 0x7d,
    ArrowUp: 0x7e,
    Up: 0x7e,
    F1: 0x7a,
    F2: 0x78,
    F3: 0x63,
    F4: 0x76,
    F5: 0x60,
    F6: 0x61,
    F7: 0x62,
    F8: 0x64,
    F9: 0x65,
    F10: 0x6d,
    F11: 0x67,
    F12: 0x6f,
    F13: 0x69,
    F14: 0x6b,
    F15: 0x71,
    F16: 0x6a,
    F17: 0x40,
    F18: 0x4f,
    F19: 0x50,
    F20: 0x5a,
    a: 0x00,
    s: 0x01,
    d: 0x02,
    f: 0x03,
    h: 0x04,
    g: 0x05,
    z: 0x06,
    x: 0x07,
    c: 0x08,
    v: 0x09,
    b: 0x0b,
    q: 0x0c,
    w: 0x0d,
    e: 0x0e,
    r: 0x0f,
    y: 0x10,
    t: 0x11,
    "1": 0x12,
    "2": 0x13,
    "3": 0x14,
    "4": 0x15,
    "6": 0x16,
    "5": 0x17,
    "=": 0x18,
    "9": 0x19,
    "7": 0x1a,
    "-": 0x1b,
    "8": 0x1c,
    "0": 0x1d,
    "]": 0x1e,
    o: 0x1f,
    u: 0x20,
    "[": 0x21,
    i: 0x22,
    p: 0x23,
    l: 0x25,
    j: 0x26,
    "'": 0x27,
    k: 0x28,
    ";": 0x29,
    "\\": 0x2a,
    ",": 0x2b,
    "/": 0x2c,
    n: 0x2d,
    m: 0x2e,
    ".": 0x2f,
    "`": 0x32,
  }),
);

const MAC_MODIFIERS: Record<KeyModifier, { readonly code: number; readonly flag: number }> = {
  Shift: { code: 0x38, flag: 0x2_0000 },
  Ctrl: { code: 0x3b, flag: 0x4_0000 },
  Alt: { code: 0x3a, flag: 0x8_0000 },
  Meta: { code: 0x37, flag: 0x10_0000 },
};

// CGEventKeyboardSetUnicodeString may drop longer strings.
const MAX_KEY_EVENT_CHARS = 20;

/**
 * Reads hardware idle time and posts keys straight to an app's process, which reaches the app
 * without activating it and leaves the user's own typing in the front app alone.
 */
function macNativeReader(load: (name: string) => unknown): MacNative {
  try {
    const koffi = load("koffi") as typeof import("koffi");
    const frameworks = "/System/Library/Frameworks";
    const graphics = koffi.load(`${frameworks}/CoreGraphics.framework/CoreGraphics`);
    const foundation = koffi.load(`${frameworks}/CoreFoundation.framework/CoreFoundation`);
    const services = koffi.load(`${frameworks}/ApplicationServices.framework/ApplicationServices`);
    const secondsSinceLastEvent = graphics.func(
      "double CGEventSourceSecondsSinceLastEventType(int32_t stateID, uint32_t eventType)",
    );
    const createKeyEvent = graphics.func(
      "void *CGEventCreateKeyboardEvent(void *source, uint16_t virtualKey, bool keyDown)",
    );
    const setUnicode = graphics.func(
      "void CGEventKeyboardSetUnicodeString(void *event, unsigned long length, str16 text)",
    );
    const setFlags = graphics.func("void CGEventSetFlags(void *event, uint64_t flags)");
    const postToPid = graphics.func("void CGEventPostToPid(int32_t pid, void *event)");
    const release = foundation.func("void CFRelease(void *object)");
    const createString = foundation.func(
      "void *CFStringCreateWithCString(void *allocator, const char *text, uint32_t encoding)",
    );
    const booleanTrue: unknown = koffi.decode(foundation.symbol("kCFBooleanTrue"), "void *");
    const createAppElement = services.func("void *AXUIElementCreateApplication(int32_t pid)");
    const setAttribute = services.func(
      "int32_t AXUIElementSetAttributeValue(void *element, void *attribute, void *value)",
    );

    const post = (pid: number, code: number, down: boolean, flags: number, text?: string) => {
      const event: unknown = createKeyEvent(null, code, down);
      if (!event) throw new Error("CGEventCreateKeyboardEvent returned null.");
      try {
        // Explicit flags keep modifiers the user is holding out of these events.
        setFlags(event, flags);
        if (text !== undefined) setUnicode(event, text.length, text);
        postToPid(pid, event);
      } finally {
        release(event);
      }
    };
    const attempt = (run: () => void) => {
      try {
        run();
        return true;
      } catch {
        return false;
      }
    };
    const typeText = (pid: number, text: string) =>
      attempt(() => {
        text.split(/\r\n|\r|\n/).forEach((line, index) => {
          if (index > 0) {
            post(pid, 0x24, true, 0);
            post(pid, 0x24, false, 0);
          }
          const chars = Array.from(line);
          for (let start = 0; start < chars.length; start += MAX_KEY_EVENT_CHARS) {
            const chunk = chars.slice(start, start + MAX_KEY_EVENT_CHARS).join("");
            post(pid, 0, true, 0, chunk);
            post(pid, 0, false, 0, chunk);
          }
        });
      });
    return {
      // The HID system state counts hardware events only, not synthetic ones like ours.
      idleSeconds: () => {
        try {
          return secondsSinceLastEvent(1, 0xffff_ffff) as number;
        } catch {
          return null;
        }
      },
      typeText,
      // Chromium's switch for its tree. AXEnhancedUserInterface would also work, but it breaks
      // window animations in some apps.
      exposeAccessibility: (pid) => {
        let app: unknown;
        let attribute: unknown;
        try {
          app = createAppElement(pid);
          attribute = createString(null, "AXManualAccessibility", 0x0800_0100);
          return Boolean(app && attribute) && setAttribute(app, attribute, booleanTrue) === 0;
        } catch {
          return false;
        } finally {
          if (attribute) release(attribute);
          if (app) release(app);
        }
      },
      pressKey: (pid, key, modifiers) => {
        const code =
          MAC_KEY_CODES.get(key) ??
          (modifiers.length > 0 ? MAC_KEY_CODES.get(key.toLowerCase()) : undefined);
        if (code === undefined)
          return modifiers.length === 0 && Array.from(key).length === 1 && typeText(pid, key);
        return attempt(() => {
          let flags = 0;
          for (const modifier of modifiers) {
            flags |= MAC_MODIFIERS[modifier].flag;
            post(pid, MAC_MODIFIERS[modifier].code, true, flags);
          }
          post(pid, code, true, flags);
          post(pid, code, false, flags);
          for (const modifier of modifiers.toReversed()) {
            flags &= ~MAC_MODIFIERS[modifier].flag;
            post(pid, MAC_MODIFIERS[modifier].code, false, flags);
          }
        });
      },
    };
  } catch {
    return NO_MAC_NATIVE;
  }
}

export function makeComputerUse(
  library: Library,
  platform: NodeJS.Platform,
  macPermissions: MacPermissions = NO_MAC_PERMISSIONS,
  responsibleApp: () => ComputerUseResponsibleApp | null = () => null,
  macNative: MacNative = NO_MAC_NATIVE,
  clock: Clock = SYSTEM_CLOCK,
) {
  const permissionHint = () => {
    if (platform !== "darwin") return "Computer Use runs only when T3 Code runs on a Mac.";
    const setup =
      "Ask the user to finish setup in Settings > Browser > Computer Use, which lists the Mac permissions it still needs.";
    const app = responsibleApp();
    return app === null || app.isT3Code
      ? setup
      : `${setup} On this Mac, macOS grants them to ${app.name}, not to T3 Code.`;
  };
  // Without Accessibility, macOS shows apps' menu bars only, so every result would be wrong.
  const requireAccessibility = () => {
    if (macPermissions().accessibility === false)
      throw refuse(
        "permission",
        `Computer Use needs Accessibility on this Mac. ${permissionHint()}`,
      );
  };
  const states = new Map<string, AppState>();
  let input: Xa11y.InputSim | undefined;

  const inputSim = () => {
    try {
      input ??= library.inputSim();
      return input;
    } catch (cause) {
      throw refuse(
        "unavailable",
        `This desktop accepts no simulated mouse or keyboard input (${cause instanceof Error ? cause.message : String(cause)}). Use refs with accessibility actions: click, set_value, perform.`,
      );
    }
  };

  const refusalFor = (cause: unknown): ComputerUseError => {
    if (isComputerUseError(cause)) return cause;
    const message = cause instanceof Error ? cause.message : String(cause);
    if (
      cause instanceof library.PermissionDeniedError ||
      cause instanceof library.AccessibilityNotEnabledError
    )
      return refuse("permission", `${message} ${permissionHint()}`);
    if (cause instanceof library.SelectorNotMatchedError) return refuse("appNotFound", message);
    if (cause instanceof library.TimeoutError) return refuse("timeout", message);
    if (
      cause instanceof library.InvalidActionDataError ||
      cause instanceof library.InvalidSelectorError
    )
      return refuse("invalidInput", message);
    if (cause instanceof library.PlatformError)
      return refuse("unavailable", `${message} ${permissionHint()}`);
    return refuse("actionFailed", message);
  };

  const appKey = (app: ComputerUseApp) =>
    app.pid === null ? `name:${app.name.toLowerCase()}` : `pid:${app.pid}`;

  const remember = (key: string, state: AppState) => {
    states.delete(key);
    states.set(key, state);
    for (const oldest of states.keys()) {
      if (states.size <= MAX_STATES) break;
      states.delete(oldest);
    }
  };

  const summary = (app: App): ComputerUseApp => ({
    name: read(() => app.name, "") || "Unnamed app",
    pid: read(() => app.pid, null),
    foreground: read(() => app.isForeground, false),
  });

  const listApps = async (): Promise<ReadonlyArray<App>> => {
    const apps = await library.App.list();
    // AT-SPI can list one process more than once; keep its first entry.
    const seen = new Set<string>();
    return apps.filter((app) => {
      const key = appKey(summary(app));
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  };

  const exposed = new Set<number>();
  const exposeAccessibility = async (app: App) => {
    const pid = read(() => app.pid, null);
    if (pid === null || exposed.has(pid)) return app;
    exposed.add(pid);
    if (macNative.exposeAccessibility(pid)) await clock.sleep(ELECTRON_WARMUP_MS);
    return app;
  };

  const resolveApp = async (target: string) => exposeAccessibility(await findApp(target));

  const findApp = async (target: string): Promise<App> => {
    const trimmed = target.trim();
    if (/^\d+$/.test(trimmed)) {
      return library.App.byPid(Number(trimmed), { timeout: 0 }).catch(() => {
        throw refuse("appNotFound", `No app with pid ${trimmed} is running. Call computer_apps.`);
      });
    }
    const exact = await library.App.byName(trimmed, { timeout: 0 }).catch(() => undefined);
    if (exact) return exact;
    const apps = await listApps();
    const wanted = trimmed.toLowerCase();
    const named = (app: App) => summary(app).name.toLowerCase();
    const match =
      apps.find((app) => named(app) === wanted) ?? apps.find((app) => named(app).includes(wanted));
    if (match) return match;
    const running = apps
      .map((app) => summary(app).name)
      .slice(0, 30)
      .join(", ");
    throw refuse(
      "appNotFound",
      `No running app is named "${trimmed}". Running: ${running || "none with accessibility"}. Start it from the shell first if it is closed.`,
    );
  };

  const pickWindow = async (
    app: App,
    query: string | undefined,
  ): Promise<{ window: Element; titles: string[] }> => {
    const windows = await app.windows().catch(() => app.children());
    if (windows.length === 0)
      throw refuse(
        "actionFailed",
        `${summary(app).name} has no open window it shares with accessibility.`,
      );
    const titles = windows.map((window) => clip(read(() => window.name, null)) || "(untitled)");
    const wanted = query?.trim().toLowerCase();
    const window =
      (wanted
        ? windows.find((window) =>
            (read(() => window.name, null) ?? "").toLowerCase().includes(wanted),
          )
        : undefined) ??
      windows.find((window) => read(() => window.active, false)) ??
      windows.find((window) => read(() => window.focused, false)) ??
      windows[0]!;
    if (wanted && !(read(() => window.name, null) ?? "").toLowerCase().includes(wanted))
      throw refuse(
        "invalidInput",
        `${summary(app).name} has no window titled like "${query}". Windows: ${titles.join(", ")}.`,
      );
    return { window, titles };
  };

  const capture = async (window: Element, maxSide: number) => {
    let shot = await library.screenshot({ element: window });
    const longest = Math.max(shot.width, shot.height);
    if (longest > maxSide) {
      const scale = maxSide / longest;
      shot = shot.resize(
        Math.max(1, Math.round(shot.width * scale)),
        Math.max(1, Math.round(shot.height * scale)),
      );
    }
    return shot;
  };

  const snapshot = async (
    params: ComputerUseSnapshotInput & ThreadScoped & { readonly maxImageSide: number },
  ): Promise<ComputerUseSnapshotResult> => {
    const app = await resolveApp(params.app);
    const { window, titles } = await pickWindow(app, params.window);
    const appSummary = summary(app);
    const key = `${params.threadId}|${appKey(appSummary)}`;
    const { view } = await readView(window, states.get(key)?.view);
    let shot: Screenshot | undefined;
    let note: string | undefined;
    if (params.includeImage !== false && macPermissions().screenRecording === false) {
      note = `No screenshot: Computer Use needs Screen & System Audio Recording on this Mac. ${permissionHint()}`;
    } else if (params.includeImage !== false) {
      shot = await capture(window, params.maxImageSide).catch((cause: unknown) => {
        const refusal = refusalFor(cause);
        note = `No screenshot: ${refusal.message}${refusal.reason === "permission" ? "" : ` ${permissionHint()}`}`;
        return undefined;
      });
    }
    const state: AppState = { app: appSummary, handle: app, window, titles, view, shot };
    remember(key, state);
    if (appSummary.pid !== null)
      remember(`${params.threadId}|name:${appSummary.name.toLowerCase()}`, state);
    return {
      app: appSummary,
      window: clip(read(() => window.name, null)) || "(untitled)",
      windows: titles,
      tree:
        renderView(view) ||
        "(This window shares no elements with accessibility; use the screenshot and x/y.)",
      truncated: view.truncated,
      ...(note === undefined ? {} : { note }),
      ...(shot === undefined
        ? {}
        : {
            screenshot: {
              mimeType: "image/jpeg" as const,
              data: Buffer.from(
                encodeJpeg(
                  { data: shot.pixels, width: shot.width, height: shot.height },
                  JPEG_QUALITY,
                ).data,
              ).toString("base64"),
              width: shot.width,
              height: shot.height,
            },
          }),
    };
  };

  const stateFor = async (threadId: string, target: string): Promise<AppState> => {
    const trimmed = target.trim();
    const known = states.get(
      `${threadId}|${/^\d+$/.test(trimmed) ? `pid:${trimmed}` : `name:${trimmed.toLowerCase()}`}`,
    );
    if (known) return known;
    const app = await resolveApp(trimmed);
    // A partial name such as "chrome" finds the snapshot taken under the app's full name.
    const snapshotted = states.get(`${threadId}|${appKey(summary(app))}`);
    if (snapshotted) return snapshotted;
    const { window, titles } = await pickWindow(app, undefined);
    return { app: summary(app), handle: app, window, titles, view: undefined, shot: undefined };
  };

  const elementFor = (state: AppState, ref: string | undefined) => {
    if (ref === undefined) return undefined;
    const element = state.view?.refs.get(ref);
    if (element) return element;
    throw refuse(
      "staleRef",
      `${ref} is not among the current refs of ${state.app.name}. Call computer_snapshot again.`,
    );
  };

  const pointFor = (
    state: AppState,
    x: number | undefined,
    y: number | undefined,
    label: string,
  ) => {
    if (x === undefined && y === undefined) return undefined;
    if (x === undefined || y === undefined)
      throw refuse("invalidInput", `Pass ${label}x and ${label}y together.`);
    if (!state.shot)
      throw refuse(
        "invalidInput",
        `Coordinates need a computer_snapshot of ${state.app.name} with its image first.`,
      );
    if (x < 0 || y < 0 || x > state.shot.width || y > state.shot.height)
      throw refuse(
        "invalidInput",
        `(${x}, ${y}) is outside the ${state.shot.width}x${state.shot.height} screenshot.`,
      );
    const [desktopX, desktopY] = state.shot.imageToDesktop(x, y);
    return [desktopX!, desktopY!];
  };

  // Pointer and keyboard input lands on whatever is in front, so bring the window there first.
  const bringToFront = (state: AppState) => state.window.activate().catch(() => undefined);

  let driver: { readonly threadId: string; readonly at: number } | undefined;
  const backgroundActions = `Ref actions through accessibility still work: click on a clickable ref, set_value, perform, ${platform === "darwin" ? "type, press" : "type with a ref"} and scroll with a ref.`;

  /**
   * Real input moves the user's pointer and types into whatever is in front, so it waits for the
   * user to pause and lets one thread drive at a time.
   */
  const drive = async <A>(
    state: AppState,
    threadId: string,
    run: (sim: Xa11y.InputSim) => Promise<A>,
  ): Promise<A> => {
    const sim = inputSim();
    const held =
      driver && driver.threadId !== threadId ? driver.at + DRIVER_HOLD_MS - clock.now() : 0;
    if (held > 0)
      throw refuse(
        "unavailable",
        `Another T3 Code thread is using the mouse and keyboard on this computer. ${backgroundActions} Otherwise try again in ${Math.ceil(held / 1_000)} seconds.`,
      );
    const deadline = clock.now() + USER_WAIT_MS;
    for (
      let idle = macNative.idleSeconds();
      idle !== null && idle * 1_000 < USER_PAUSE_MS;
      idle = macNative.idleSeconds()
    ) {
      const pause = USER_PAUSE_MS - idle * 1_000;
      if (clock.now() + pause > deadline)
        throw refuse(
          "unavailable",
          `The user is using this Mac right now, so Computer Use will not take over the mouse and keyboard. ${backgroundActions} Otherwise wait a moment and try again, or ask the user.`,
        );
      await clock.sleep(pause);
    }
    driver = { threadId, at: clock.now() };
    try {
      await bringToFront(state);
      return await run(sim);
    } finally {
      driver = { threadId, at: clock.now() };
    }
  };

  const isScrollBar = (element: Element) => read(() => element.role, "") === "scroll_bar";
  // A hidden bar can report a 1x1 box, which has no orientation and must match neither axis.
  const runsAlong = (element: Element, vertical: boolean) => {
    const rect = read(() => element.bounds, null);
    return rect !== null && (vertical ? rect.height > rect.width : rect.width > rect.height);
  };
  const span = (element: Element, vertical: boolean) => {
    const rect = read(() => element.bounds, null);
    return rect === null ? 0 : vertical ? rect.height : rect.width;
  };
  // xa11y reports scroll areas as plain groups; their native role is only in `raw`.
  const isScrollArea = (element: Element) => {
    const raw = read(() => element.raw, {} as Record<string, unknown>);
    return SCROLL_AREA_ROLES.has(String(raw.ax_role ?? raw.atspi_role ?? ""));
  };

  const scrollAreaFor = async (element: Element) => {
    let current: Element | null = element;
    for (let depth = 0; current !== null && depth <= MAX_SCROLL_ANCESTORS; depth += 1) {
      if (isScrollArea(current)) return current;
      current = await current.parent().catch(() => null);
    }
    return undefined;
  };

  /**
   * Scrolls by setting the scroll bars of the area holding `start`, which needs no pointer.
   * Undefined when that does not work, so the caller falls back to the wheel.
   */
  const scrollWithBars = async (
    start: Element,
    deltaX: number,
    deltaY: number,
  ): Promise<{ readonly moved: boolean } | undefined> => {
    const area = await scrollAreaFor(start);
    if (area === undefined) return undefined;
    const parts = await area.children().catch(() => [] as Element[]);
    const barFor = (from: ReadonlyArray<Element>, vertical: boolean) =>
      from.find((part) => isScrollBar(part) && runsAlong(part, vertical));
    const moves: Array<{
      readonly vertical: boolean;
      readonly now: number;
      readonly next: number;
    }> = [];
    for (const [delta, vertical] of [
      [deltaX, false],
      [deltaY, true],
    ] as const) {
      if (delta === 0) continue;
      const bar = barFor(parts, vertical);
      const now = bar === undefined ? null : read(() => bar.numericValue, null);
      if (bar === undefined || now === null) return undefined;
      const min = read(() => bar.minValue, null) ?? 0;
      const max = read(() => bar.maxValue, null) ?? 1;
      const range = max - min;
      const overflow =
        Math.max(
          0,
          ...parts.filter((part) => !isScrollBar(part)).map((part) => span(part, vertical)),
        ) - span(area, vertical);
      // AT-SPI bars count pixels; macOS bars run 0 to 1 across the content's overflow.
      const perLine =
        range > 2 ? LINE_PIXELS : overflow > 0 ? (range * LINE_PIXELS) / overflow : range / 10;
      const next = Math.min(max, Math.max(min, now + delta * perLine));
      if (next !== now) {
        const set = await bar.setNumericValue(next).then(
          () => true,
          () => false,
        );
        if (!set) return undefined;
      }
      moves.push({ vertical, now, next });
    }
    const changed = moves.filter((move) => move.next !== move.now);
    if (changed.length === 0) return { moved: false };
    // Some apps accept a new value without scrolling, so trust only a value that moved.
    const after = await area.children().catch(() => [] as Element[]);
    for (const move of changed) {
      const bar = barFor(after, move.vertical);
      if (bar === undefined || read(() => bar.numericValue, null) === move.now) return undefined;
    }
    return { moved: true };
  };

  /** With no ref, scrolls the window's longest scroll bar along the main axis asked for. */
  const mainScrollBar = (state: AppState, vertical: boolean) =>
    [...(state.view?.refs.values() ?? [])]
      .filter((element) => isScrollBar(element) && runsAlong(element, vertical))
      .toSorted((left, right) => span(right, vertical) - span(left, vertical))[0];

  /** What the action changed in the window, read the way the last snapshot read it. */
  const changesIn = async (state: AppState, previous: View) => {
    let text: string;
    try {
      const { view, changes } = await readView(state.window, previous);
      state.view = view;
      text = describeChanges(changes, view);
    } catch {
      state.view = undefined;
      text = `The ${state.app.name} window no longer answers; it may have closed. Call computer_snapshot to see the app.`;
    }
    const windows = await state.handle.windows().catch(() => undefined);
    if (windows !== undefined) {
      const titles = windows.map((window) => clip(read(() => window.name, null)) || "(untitled)");
      const opened = titles.filter((title) => !state.titles.includes(title));
      state.titles = titles;
      if (opened.length > 0)
        text += `\nNew window: ${opened.map((title) => `"${title}"`).join(", ")}. Snapshot it with \`window\`.`;
    }
    return text;
  };

  const act = async (params: ComputerUseActInput & ThreadScoped) => {
    const state = await stateFor(params.threadId, params.app);
    const previous = state.view;
    const { done } = await perform(state, params);
    if (previous === undefined) return { done };
    if (params.action !== "wait") await clock.sleep(SETTLE_MS);
    return { done, changes: await changesIn(state, previous) };
  };

  const waitFor = async (state: AppState, params: ComputerUseActInput) => {
    const target = elementFor(state, params.ref);
    // A ref waits on its role and exact name, since an element handle cannot be watched.
    const role = target ? read(() => target.role, "") : params.role;
    const name = target ? read(() => target.name, null) : undefined;
    const text = target ? undefined : params.text;
    if (!text && !role) throw refuse("invalidInput", "wait needs text, role or ref.");
    const quote = (value: string) => {
      if (!value.includes('"')) return `"${value}"`;
      if (!value.includes("'")) return `'${value}'`;
      throw refuse("invalidInput", "wait text cannot hold both ' and \".");
    };
    const selector = name
      ? `${role}[name=${quote(name)}]`
      : text
        ? `${role ?? ""}[name*=${quote(text)}], ${role ?? ""}[value*=${quote(text)}]`
        : role!;
    const seconds = Math.min(params.seconds ?? WAIT_SECONDS, MAX_WAIT_SECONDS);
    const span = `${seconds} second${seconds === 1 ? "" : "s"}`;
    const what = target ? describe(target) : `${role ?? "Text"}${text ? ` "${text}"` : ""}`;
    const locator = state.handle.locator(selector);
    const met = await (
      params.gone || target ? locator.waitHidden(seconds) : locator.waitVisible(seconds)
    ).then(
      () => true,
      (cause: unknown) => {
        if (cause instanceof library.TimeoutError) return false;
        throw cause;
      },
    );
    if (params.gone || target)
      return { done: met ? `${what} is gone.` : `${what} is still there after ${span}.` };
    return { done: met ? `${what} appeared.` : `${what} did not appear within ${span}.` };
  };

  const perform = async (
    state: AppState,
    params: ComputerUseActInput & ThreadScoped,
  ): Promise<{ readonly done: string }> => {
    const element = elementFor(state, params.ref);
    const point = pointFor(state, params.x, params.y, "");
    const target = element ?? point;
    const pid = state.app.pid;
    const needTarget = () => {
      if (target === undefined)
        throw refuse("invalidInput", `${params.action} needs ref, or x and y.`);
      return target;
    };
    const what = element
      ? describe(element)
      : point
        ? `(${params.x}, ${params.y})`
        : state.app.name;
    switch (params.action) {
      case "click": {
        const button = params.button ?? "left";
        const count = params.clickCount ?? 1;
        // An accessibility press needs no pointer, focus or visible window.
        if (
          element &&
          button === "left" &&
          count === 1 &&
          read(() => element.actions, [] as string[]).includes("press")
        ) {
          const pressed = await element.press().then(
            () => true,
            () => false,
          );
          if (pressed) return { done: `Pressed ${what}.` };
        }
        const at = needTarget();
        await drive(state, params.threadId, (sim) => sim.click(at, { button, count }));
        return {
          done: `Clicked ${what}${count > 1 ? ` ${count} times` : ""}${button === "left" ? "" : ` with the ${button} button`}.`,
        };
      }
      case "type": {
        const text = params.text;
        if (text === undefined) throw refuse("invalidInput", "type needs text.");
        if (element) {
          await element.focus().catch(() => undefined);
          const typed = await element.typeText(text).then(
            () => true,
            () => false,
          );
          if (typed) return { done: `Typed into ${what}.` };
        }
        if (!point && pid !== null && macNative.typeText(pid, text))
          return { done: `Typed ${text.length} characters into ${what}.` };
        await drive(state, params.threadId, async (sim) => {
          if (point) await sim.click(point);
          else if (element) await element.focus().catch(() => undefined);
          await sim.typeText(text);
        });
        return { done: `Typed ${text.length} characters into ${what}.` };
      }
      case "set_value": {
        if (!element) throw refuse("invalidInput", "set_value needs ref.");
        if (params.value === undefined) throw refuse("invalidInput", "set_value needs value.");
        const numeric = Number(params.value);
        if (
          read(() => element.numericValue, null) !== null &&
          params.value.trim() !== "" &&
          Number.isFinite(numeric)
        )
          await element.setNumericValue(numeric);
        else await element.setValue(params.value);
        return { done: `Set ${what}.` };
      }
      case "press": {
        const key = params.key;
        if (!key) throw refuse("invalidInput", "press needs key.");
        const modifiers = params.modifiers ?? [];
        const done = { done: `Pressed ${[...modifiers, key].join("+")}.` };
        if (element) await element.focus().catch(() => undefined);
        if (pid !== null && macNative.pressKey(pid, key, modifiers)) return done;
        await drive(state, params.threadId, async (sim) => {
          // Activating the window can move focus back to where the window last had it.
          if (element) await element.focus().catch(() => undefined);
          if (modifiers.length > 0) await sim.chord(key, [...modifiers]);
          else await sim.press(key);
        });
        return done;
      }
      case "scroll": {
        const deltaX = params.deltaX ?? 0;
        const deltaY = params.deltaY ?? 0;
        if (deltaX === 0 && deltaY === 0) {
          if (!element)
            throw refuse(
              "invalidInput",
              "scroll needs deltaX or deltaY, or a ref to scroll into view.",
            );
          // macOS has no general scroll-into-view call; some elements offer AXScrollToVisible.
          if (read(() => element.actions, [] as string[]).includes("scroll_to_visible"))
            await element.performAction("scroll_to_visible");
          else if (platform === "darwin")
            throw refuse(
              "actionFailed",
              `${what} cannot scroll itself into view on macOS. Scroll with deltaY and a ref in the same list.`,
            );
          else await element.scrollIntoView();
          return { done: `Scrolled ${what} into view.` };
        }
        const start = point ? undefined : (element ?? mainScrollBar(state, deltaY !== 0));
        if (start) {
          const scrolled = await scrollWithBars(start, deltaX, deltaY);
          if (scrolled)
            return {
              done: scrolled.moved
                ? `Scrolled ${what}.`
                : `${what} is already scrolled as far as it goes that way.`,
            };
        }
        await drive(state, params.threadId, (sim) =>
          sim.scroll(target ?? state.window, deltaX, deltaY),
        );
        return { done: `Scrolled ${what}.` };
      }
      case "drag": {
        const from = needTarget();
        const to = elementFor(state, params.toRef) ?? pointFor(state, params.toX, params.toY, "to");
        if (to === undefined) throw refuse("invalidInput", "drag needs toRef, or toX and toY.");
        await drive(state, params.threadId, (sim) => sim.drag(from, to));
        return { done: `Dragged ${what}.` };
      }
      case "hover": {
        const at = needTarget();
        await drive(state, params.threadId, (sim) => sim.moveTo(at));
        return { done: `Moved the pointer to ${what}.` };
      }
      case "perform": {
        if (!element) throw refuse("invalidInput", "perform needs ref.");
        if (!params.name) throw refuse("invalidInput", "perform needs name.");
        const method = ACTION_METHODS[params.name as keyof typeof ACTION_METHODS];
        if (method) await element[method]();
        else await element.performAction(params.name);
        return { done: `Performed ${params.name} on ${what}.` };
      }
      case "wait":
        return waitFor(state, params);
      case "activate": {
        await state.window.activate();
        return { done: `Brought ${state.app.name} to the front.` };
      }
    }
  };

  const apps = async (params: ComputerUseAppsInput) => {
    const wanted = params.query?.trim().toLowerCase();
    const listed = (await listApps()).map(summary);
    return {
      apps: (wanted
        ? listed.filter((app) => app.name.toLowerCase().includes(wanted))
        : listed
      ).toSorted(
        (left, right) =>
          Number(right.foreground) - Number(left.foreground) || left.name.localeCompare(right.name),
      ),
    };
  };

  const handle = async (request: ComputerUseWorkerRequest): Promise<ComputerUseWorkerReply> => {
    try {
      if (request.method === "permissions") {
        return { id: request.id, ok: true, result: macPermissions() };
      }
      requireAccessibility();
      const result =
        request.method === "apps"
          ? await apps(request.params)
          : request.method === "snapshot"
            ? await snapshot(request.params)
            : await act(request.params);
      return { id: request.id, ok: true, result };
    } catch (cause) {
      const refusal = refusalFor(cause);
      return { id: request.id, ok: false, reason: refusal.reason, detail: refusal.message };
    }
  };

  return { handle };
}

/**
 * Serves the server's requests one at a time, one JSON line each. Native accessibility and input
 * calls can crash or hang, so they run here; the server kills this process on a missed deadline.
 */
export async function runComputerUseWorker(): Promise<void> {
  const load = NodeModule.createRequire(import.meta.url);
  // oxlint-disable-next-line t3code/no-global-process-runtime -- this worker runs in its own process, outside any Effect runtime.
  const platform = process.platform;
  const macPermissions = platform === "darwin" ? macPermissionReader(load) : NO_MAC_PERMISSIONS;
  const askMacPermission = platform === "darwin" ? macPermissionAsker(load) : () => {};
  // Read only when a hint needs it: the setup probe starts a worker every two seconds.
  let app: ComputerUseResponsibleApp | null | undefined;
  const responsibleApp = () => {
    if (app === undefined) app = readResponsibleAppSync(process.pid, process.execPath);
    return app;
  };
  let handle: ReturnType<typeof makeComputerUse>["handle"];
  try {
    handle = makeComputerUse(
      load("@crowecawcaw/xa11y") as Library,
      platform,
      macPermissions,
      responsibleApp,
      platform === "darwin" ? macNativeReader(load) : NO_MAC_NATIVE,
    ).handle;
  } catch (cause) {
    const detail = `Computer Use could not load its accessibility library on this machine: ${cause instanceof Error ? cause.message : String(cause)}`;
    handle = async (request) =>
      request.method === "permissions"
        ? { id: request.id, ok: true, result: macPermissions() }
        : { id: request.id, ok: false, reason: "unavailable", detail };
  }
  let queue = Promise.resolve();
  NodeReadline.createInterface({ input: process.stdin }).on("line", (line) => {
    const request = JSON.parse(line) as ComputerUseWorkerRequest;
    queue = queue.then(async () => {
      if (request.method === "permissions" && request.params.ask !== undefined)
        askMacPermission(request.params.ask);
      process.stdout.write(`${JSON.stringify(await handle(request))}\n`);
    });
  });
}
