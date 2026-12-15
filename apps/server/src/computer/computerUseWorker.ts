import * as NodeModule from "node:module";
import * as NodeReadline from "node:readline";

import type * as Xa11y from "@crowecawcaw/xa11y";
import { ComputerUseError } from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import type {
  ComputerUseActInput,
  ComputerUseApp,
  ComputerUseAppsInput,
  ComputerUseErrorReason,
  ComputerUseResponsibleApp,
  ComputerUseSnapshotInput,
  ComputerUseSnapshotResult,
  ComputerUseStatus,
} from "@t3tools/contracts";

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
  | { readonly method: "permissions"; readonly params: Record<string, never> }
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

const isComputerUseError = Schema.is(ComputerUseError);

const refuse = (reason: ComputerUseErrorReason, detail: string) =>
  new ComputerUseError({ reason, detail });

const MAX_NODES = 900;
const MAX_DEPTH = 40;
const MAX_TEXT = 160;
// Each state holds element handles and a screenshot; the oldest go once a busy worker keeps many.
const MAX_STATES = 24;
// Containers that carry no name, value or action only add indentation.
const STRUCTURAL_ROLES = new Set([
  "group",
  "generic",
  "unknown",
  "filler",
  "panel",
  "section",
  "layered_pane",
  "split_pane",
  "layout_table",
  "layout_table_row",
  "layout_table_cell",
]);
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

interface AppState {
  readonly app: ComputerUseApp;
  readonly window: Element;
  readonly refs: ReadonlyMap<string, Element>;
  /** Maps screenshot pixels back to the desktop; absent when the capture failed. */
  readonly shot: Screenshot | undefined;
}

const clip = (text: string | null | undefined) => {
  const flat = (text ?? "").replace(/\s+/g, " ").trim();
  return flat.length > MAX_TEXT ? `${flat.slice(0, MAX_TEXT - 1)}…` : flat;
};

const read = <A>(get: () => A, fallback: A): A => {
  try {
    return get();
  } catch {
    return fallback;
  }
};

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

export function makeComputerUse(
  library: Library,
  platform: NodeJS.Platform,
  macPermissions: MacPermissions = NO_MAC_PERMISSIONS,
  responsibleApp: () => ComputerUseResponsibleApp | null = () => null,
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

  const resolveApp = async (target: string): Promise<App> => {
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

  const renderTree = async (window: Element) => {
    const lines: string[] = [];
    const refs = new Map<string, Element>();
    let nodes = 0;
    let truncated = false;
    const windowVisible = read(() => window.visible, true);
    const visit = async (element: Element, depth: number, indent: number): Promise<void> => {
      if (nodes >= MAX_NODES) {
        truncated = true;
        return;
      }
      nodes += 1;
      const role = read(() => element.role, "element");
      const name = clip(read(() => element.name, null));
      const value = clip(read(() => element.value, null));
      const actions = read(() => element.actions, [] as string[]);
      const structural = STRUCTURAL_ROLES.has(role) && !name && !value && actions.length === 0;
      let childIndent = indent;
      if (!structural) {
        const ref = `e${refs.size + 1}`;
        refs.set(ref, element);
        const states = [
          read(() => element.focused, false) ? "focused" : "",
          read(() => element.enabled, true) ? "" : "disabled",
          read(() => element.checked, null) === null ? "" : `checked=${element.checked}`,
          read(() => element.selected, false) ? "selected" : "",
          read(() => element.expanded, null) === null
            ? ""
            : element.expanded
              ? "expanded"
              : "collapsed",
          read(() => element.editable, false) ? "editable" : "",
        ].filter(Boolean);
        const extraActions = actions.filter((action) => action !== "press" && action !== "focus");
        lines.push(
          `${"  ".repeat(indent)}- ${role}${name ? ` "${name}"` : ""} [${ref}]` +
            (value && value !== name ? ` value="${value}"` : "") +
            (states.length > 0 ? ` (${states.join(", ")})` : "") +
            (actions.includes("press") ? " clickable" : "") +
            (extraActions.length > 0 ? ` actions=${extraActions.join(",")}` : ""),
        );
        childIndent = indent + 1;
      }
      if (depth >= MAX_DEPTH) return;
      const children = await element.children().catch(() => [] as Element[]);
      for (const child of children) {
        if (windowVisible && read(() => child.visible, true) === false) continue;
        await visit(child, depth + 1, childIndent);
        if (nodes >= MAX_NODES) {
          truncated = true;
          return;
        }
      }
    };
    await visit(window, 0, 0);
    return { tree: lines.join("\n"), refs, truncated };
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
    const { tree, refs, truncated } = await renderTree(window);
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
    const appSummary = summary(app);
    const state = { app: appSummary, window, refs, shot };
    remember(`${params.threadId}|${appKey(appSummary)}`, state);
    if (appSummary.pid !== null)
      remember(`${params.threadId}|name:${appSummary.name.toLowerCase()}`, state);
    return {
      app: appSummary,
      window: clip(read(() => window.name, null)) || "(untitled)",
      windows: titles,
      tree:
        tree || "(This window shares no elements with accessibility; use the screenshot and x/y.)",
      truncated,
      ...(note === undefined ? {} : { note }),
      ...(shot === undefined
        ? {}
        : {
            screenshot: {
              mimeType: "image/png" as const,
              data: shot.toPng().toString("base64"),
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
    const { window } = await pickWindow(app, undefined);
    return { app: summary(app), window, refs: new Map(), shot: undefined };
  };

  const elementFor = (state: AppState, ref: string | undefined) => {
    if (ref === undefined) return undefined;
    const element = state.refs.get(ref);
    if (element) return element;
    throw refuse(
      "staleRef",
      `${ref} is not in the latest snapshot of ${state.app.name}. Call computer_snapshot again.`,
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

  const act = async (
    params: ComputerUseActInput & ThreadScoped,
  ): Promise<{ readonly done: string }> => {
    const state = await stateFor(params.threadId, params.app);
    const element = elementFor(state, params.ref);
    const point = pointFor(state, params.x, params.y, "");
    const target = element ?? point;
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
        const sim = inputSim();
        await bringToFront(state);
        await sim.click(at, { button, count });
        return {
          done: `Clicked ${what}${count > 1 ? ` ${count} times` : ""}${button === "left" ? "" : ` with the ${button} button`}.`,
        };
      }
      case "type": {
        if (params.text === undefined) throw refuse("invalidInput", "type needs text.");
        if (element) {
          await element.focus().catch(() => undefined);
          const typed = await element.typeText(params.text).then(
            () => true,
            () => false,
          );
          if (typed) return { done: `Typed into ${what}.` };
        } else if (point) {
          const sim = inputSim();
          await bringToFront(state);
          await sim.click(point);
        }
        const sim = inputSim();
        await bringToFront(state);
        await sim.typeText(params.text);
        return { done: `Typed ${params.text.length} characters into ${what}.` };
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
        if (!params.key) throw refuse("invalidInput", "press needs key.");
        const sim = inputSim();
        await bringToFront(state);
        if (element) await element.focus().catch(() => undefined);
        const modifiers = params.modifiers ?? [];
        if (modifiers.length > 0) await sim.chord(params.key, [...modifiers]);
        else await sim.press(params.key);
        return { done: `Pressed ${[...modifiers, params.key].join("+")}.` };
      }
      case "scroll": {
        if (element && params.deltaX === undefined && params.deltaY === undefined) {
          await element.scrollIntoView();
          return { done: `Scrolled ${what} into view.` };
        }
        const sim = inputSim();
        await bringToFront(state);
        await sim.scroll(target ?? state.window, params.deltaX ?? 0, params.deltaY ?? 0);
        return { done: `Scrolled ${what}.` };
      }
      case "drag": {
        const from = needTarget();
        const to = elementFor(state, params.toRef) ?? pointFor(state, params.toX, params.toY, "to");
        if (to === undefined) throw refuse("invalidInput", "drag needs toRef, or toX and toY.");
        const sim = inputSim();
        await bringToFront(state);
        await sim.drag(from, to);
        return { done: `Dragged ${what}.` };
      }
      case "hover": {
        const at = needTarget();
        const sim = inputSim();
        await bringToFront(state);
        await sim.moveTo(at);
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
      process.stdout.write(`${JSON.stringify(await handle(request))}\n`);
    });
  });
}
