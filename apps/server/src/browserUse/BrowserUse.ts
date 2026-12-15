import {
  type BrowserUseActResult,
  type BrowserUseBrowserId,
  type BrowserUseCheckResult,
  type BrowserUseCloseInput,
  type BrowserUseCloseResult,
  type BrowserUseConnection,
  BrowserUseError,
  type BrowserUseErrorReason,
  type BrowserUseEvaluateResult,
  type BrowserUseNavigateInput,
  type BrowserUseOpenInput,
  type BrowserUseSnapshotInput,
  type BrowserUseSnapshotResult,
  type BrowserUseStatus,
  type BrowserUseTab,
  type BrowserUseTabsResult,
  isBrowserUseError,
  type PreviewAutomationActInputs,
  type PreviewAutomationEvaluateInput,
  type PreviewAutomationSnapshotMetadata,
  type PreviewAutomationWaitForInput,
  type ThreadId,
} from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import { normalizePreviewUrl } from "@t3tools/shared/preview";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FiberHandle from "effect/FiberHandle";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schedule from "effect/Schedule";
import * as Semaphore from "effect/Semaphore";

import * as ServerConfig from "../config.ts";
import * as ServerBrowserPage from "../preview/ServerBrowserPage.ts";
import * as ServerSettings from "../serverSettings.ts";
import {
  BROWSERS,
  type BrowserDefinition,
  type HostPaths,
  parseDevToolsActivePort,
  singletonLockPid,
} from "./browsers.ts";
import {
  BrowserUseCdpSession,
  launchDetached,
  type OwnPage,
  openCdpSocket,
  probeDebugging,
  processAlive,
  TAB_GROUP_COLORS,
  TAB_GROUP_EXTENSION,
} from "./BrowserUseCdp.ts";

/** Each action Browser Use runs in a page, with its input as `browser_use_act` decodes it. */
export type BrowserUseAction = {
  readonly [Action in keyof typeof PreviewAutomationActInputs]: {
    readonly action: Action;
    readonly input: (typeof PreviewAutomationActInputs)[Action]["Type"];
  };
}[keyof typeof PreviewAutomationActInputs];

export class BrowserUse extends Context.Service<
  BrowserUse,
  {
    /** What setup shows: each installed browser, whether remote debugging is on, the connection. */
    readonly status: Effect.Effect<BrowserUseStatus>;
    /** Opens the browser's remote debugging page on the machine that runs T3 Code. */
    readonly openDebugging: (browser: BrowserUseBrowserId) => Effect.Effect<void, BrowserUseError>;
    /** Connects, opens a background tab, reads its title and closes it. */
    readonly check: Effect.Effect<BrowserUseCheckResult, BrowserUseError>;
    readonly tabs: (threadId: ThreadId) => Effect.Effect<BrowserUseTabsResult, BrowserUseError>;
    readonly open: (
      threadId: ThreadId,
      input: BrowserUseOpenInput,
    ) => Effect.Effect<BrowserUseTab, BrowserUseError>;
    readonly navigate: (
      threadId: ThreadId,
      input: BrowserUseNavigateInput,
    ) => Effect.Effect<BrowserUseTab, BrowserUseError>;
    readonly snapshot: (
      threadId: ThreadId,
      input: BrowserUseSnapshotInput,
    ) => Effect.Effect<BrowserUseSnapshotResult, BrowserUseError>;
    readonly act: (
      threadId: ThreadId,
      tabId: string | undefined,
      action: BrowserUseAction,
    ) => Effect.Effect<BrowserUseActResult, BrowserUseError>;
    readonly waitFor: (
      threadId: ThreadId,
      input: PreviewAutomationWaitForInput,
    ) => Effect.Effect<BrowserUseTab, BrowserUseError>;
    readonly evaluate: (
      threadId: ThreadId,
      input: PreviewAutomationEvaluateInput,
    ) => Effect.Effect<BrowserUseEvaluateResult, BrowserUseError>;
    readonly close: (
      threadId: ThreadId,
      input: BrowserUseCloseInput,
    ) => Effect.Effect<BrowserUseCloseResult, BrowserUseError>;
  }
>()("t3/browserUse/BrowserUse") {}

// Long enough for a slow model's pause between calls, short enough that the browser's
// "controlled by automated software" banner goes away soon after the agent stops.
const IDLE_DISCONNECT = "2 minutes";
// Under the 60-second tool timeout some providers apply; the attempt keeps waiting after it.
const ALLOW_WAIT = "45 seconds";
const NAVIGATION_TIMEOUT_MS = 30_000;
const SNAPSHOT_ATTEMPTS = 3;
const SNAPSHOT_RETRY = "400 millis";
const EVALUATE_TIMEOUT_MS = 15_000;
const CHECK_PAGE = "data:text/html,<title>T3 Code</title>";

// A background tab leaves the user's tab active, focused and visible. A new window, even an
// inactive one, covers theirs, and Chrome ignores a minimized state for it on some systems.
// Focus emulation (BrowserUseCdp) keeps the background tab rendering.
const NEW_TAB = (url: string) => ({ url, background: true });

const NO_SUBSTITUTE = "Do not use another browser or tool instead.";

// A thread's tab group until its agent names it.
const DEFAULT_GROUP_TITLE = "T3 Code";

/** The same color for a thread's group each time Browser Use makes it. */
const groupColor = (threadId: ThreadId) => {
  let hash = 0;
  for (const char of threadId) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return TAB_GROUP_COLORS[hash % TAB_GROUP_COLORS.length]!;
};

const failure = (reason: BrowserUseErrorReason, detail: string) =>
  new BrowserUseError({ reason, detail });

const noBrowser = () =>
  failure(
    "noBrowser",
    `Browser Use needs Chrome, Edge, Brave, Vivaldi or Chromium on the machine that runs T3 Code, and none is installed there. Ask the user to install one. ${NO_SUBSTITUTE}`,
  );
const notRunning = (browser: BrowserDefinition) =>
  failure(
    "notRunning",
    `${browser.name} is not open on the machine that runs T3 Code. Ask the user to open ${browser.name}, then try again. ${NO_SUBSTITUTE}`,
  );
const debuggingOff = (browser: BrowserDefinition) =>
  failure(
    "debuggingOff",
    `Remote debugging is off in ${browser.name}. Ask the user to open ${browser.debuggingUrl} in ${browser.name} and turn on "Allow remote debugging for this browser instance", or to finish Browser Use setup in T3 Code's settings. Then try again. ${NO_SUBSTITUTE}`,
  );
const waitingForAllow = (browser: BrowserDefinition) =>
  failure(
    "waitingForAllow",
    `${browser.name} is asking the user to allow remote debugging. Ask them to click Allow in ${browser.name}, then try again. ${NO_SUBSTITUTE}`,
  );
const declined = (browser: BrowserDefinition) =>
  failure(
    "declined",
    `The user clicked Cancel when ${browser.name} asked to allow remote debugging. Ask them to try again and click Allow. ${NO_SUBSTITUTE}`,
  );
const disconnected = (browser: BrowserDefinition | undefined) =>
  failure(
    "disconnected",
    `${browser?.name ?? "The browser"} closed the connection. Try again; it may ask the user to allow it again.`,
  );
const tabNotFound = (tabId: string | undefined) =>
  failure(
    "tabNotFound",
    tabId === undefined
      ? "You have no Browser Use tab in this thread. Open one with browser_use_open."
      : `Browser Use tab ${tabId} is not open in this thread. Call browser_use_tabs, or open one with browser_use_open.`,
  );

/** A page action's failure, with Playwright's reason. */
const actionFailure = (cause: unknown) => {
  const error = ServerBrowserPage.toOperationError(cause);
  if (error.tag === "PreviewAutomationTimeoutError") return failure("timeout", error.message);
  if (
    error.tag === "PreviewAutomationInvalidSelectorError" ||
    error.tag === "PreviewAutomationTargetNotEditableError"
  ) {
    return failure("invalidInput", error.message);
  }
  return failure("actionFailed", error.message);
};

interface FoundBrowser {
  readonly definition: BrowserDefinition;
  readonly running: boolean;
  /** Set while the browser listens for remote debugging. */
  readonly endpoint: { readonly port: number; readonly path: string } | undefined;
}

interface AgentTab {
  readonly threadId: ThreadId;
  readonly targetId: string;
  readonly lock: Semaphore.Semaphore;
}

const make = Effect.gen(function* () {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const settings = yield* ServerSettings.ServerSettingsService;
  const serverConfig = yield* ServerConfig.ServerConfig;
  const tabGroupExtension = path.join(serverConfig.stateDir, "browser-use-extension");
  const host: HostPaths = {
    platform: yield* HostProcess.Platform,
    home: yield* HostProcess.HomeDirectory,
    environment: yield* HostProcess.Environment,
    path,
  };
  const idleDisconnect = yield* FiberHandle.make();
  const runFork = Effect.runForkWith(yield* Effect.context<never>());

  let session: BrowserUseCdpSession | undefined;
  let sessionBrowser: BrowserDefinition | undefined;
  let attempt:
    | {
        readonly key: string;
        readonly connected: Promise<BrowserUseCdpSession>;
        readonly cancel: () => void;
      }
    | undefined;
  let connection: BrowserUseConnection = "idle";
  let busy = 0;
  let nextTab = 1;
  const tabs = new Map<string, AgentTab>();
  const lastTab = new Map<ThreadId, string>();
  /** Each thread's tab group in the browser, and the name its agent gave it. */
  const groups = new Map<ThreadId, { id: number | null; title: string }>();
  const grouping = Semaphore.makeUnsafe(1);
  let extensionWritten = false;

  const exists = (target: string) =>
    fileSystem.exists(target).pipe(Effect.orElseSucceed(() => false));

  const isRunning = Effect.fn("BrowserUse.isRunning")(function* (dataDirectory: string) {
    // Windows holds `lockfile` open while the browser runs; elsewhere `SingletonLock` names its pid.
    if (host.platform === "win32") return yield* exists(path.join(dataDirectory, "lockfile"));
    const target = yield* fileSystem
      .readLink(path.join(dataDirectory, "SingletonLock"))
      .pipe(Effect.option);
    const pid = Option.isSome(target) ? singletonLockPid(target.value) : undefined;
    return pid !== undefined && processAlive(pid);
  });

  const discoverBrowser = Effect.fn("BrowserUse.discoverBrowser")(function* (
    definition: BrowserDefinition,
  ) {
    const dataDirectory = definition.dataDirectory(host);
    if (dataDirectory === undefined || !(yield* exists(dataDirectory))) return [];
    const running = yield* isRunning(dataDirectory);
    if (!running) return [{ definition, running, endpoint: undefined }];
    const endpoint = yield* fileSystem
      .readFileString(path.join(dataDirectory, "DevToolsActivePort"))
      .pipe(
        Effect.map(parseDevToolsActivePort),
        Effect.orElseSucceed(() => undefined),
      );
    // A file left from an earlier session names a port nothing listens on.
    const listening =
      endpoint !== undefined && (yield* Effect.promise(() => probeDebugging(endpoint.port)));
    return [{ definition, running, endpoint: listening ? endpoint : undefined }];
  });

  const discover = Effect.forEach(BROWSERS, discoverBrowser, { concurrency: "unbounded" }).pipe(
    Effect.map((found): ReadonlyArray<FoundBrowser> => found.flat()),
    Effect.withSpan("BrowserUse.discover"),
  );

  const savedBrowser = settings.getSettings.pipe(
    Effect.map((current) => current.browserUseBrowser),
    Effect.orElseSucceed(() => null),
  );

  const choose = (found: ReadonlyArray<FoundBrowser>, saved: BrowserUseBrowserId | null) =>
    found.find((browser) => browser.definition.id === saved) ??
    found.find((browser) => browser.endpoint !== undefined) ??
    found.find((browser) => browser.running) ??
    found[0];

  const status: BrowserUse["Service"]["status"] = Effect.gen(function* () {
    const found = yield* discover;
    return {
      browsers: found.map(({ definition, running, endpoint }) => ({
        id: definition.id,
        name: definition.name,
        running,
        debugging: endpoint !== undefined,
        debuggingUrl: definition.debuggingUrl,
      })),
      active: choose(found, yield* savedBrowser)?.definition.id ?? null,
      connection,
    };
  }).pipe(Effect.withSpan("BrowserUse.status"));

  const forgetTab = (tabId: string) => {
    const tab = tabs.get(tabId);
    if (tab === undefined) return;
    tabs.delete(tabId);
    session?.forget(tab.targetId);
    if (lastTab.get(tab.threadId) !== tabId) return;
    const remaining = [...tabs].findLast(([, other]) => other.threadId === tab.threadId);
    if (remaining) lastTab.set(tab.threadId, remaining[0]);
    else lastTab.delete(tab.threadId);
  };

  const tabIdOf = (targetId: string) => [...tabs].find(([, tab]) => tab.targetId === targetId)?.[0];

  const addTab = (threadId: ThreadId, targetId: string) => {
    const tabId = `tab-${nextTab++}`;
    tabs.set(tabId, { threadId, targetId, lock: Semaphore.makeUnsafe(1) });
    lastTab.set(threadId, tabId);
    return tabId;
  };

  /**
   * Puts an agent tab in its thread's tab group, so the user can collapse or move the thread's
   * tabs together. A browser without tab groups, or that refuses the extension, still works.
   */
  const groupTab = (threadId: ThreadId, targetId: string, name: string | undefined) =>
    grouping
      .withPermits(1)(
        Effect.gen(function* () {
          const connected = session;
          if (connected === undefined) return;
          const current = groups.get(threadId);
          const title = name ?? current?.title ?? DEFAULT_GROUP_TITLE;
          const id = yield* Effect.tryPromise({
            try: () =>
              connected.tabGroups.group({
                targetId,
                groupId: current?.id ?? null,
                title,
                rename: name !== undefined,
                color: groupColor(threadId),
              }),
            catch: (cause) => failure("actionFailed", String(cause)),
          });
          groups.set(threadId, { id, title });
        }),
      )
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Browser Use could not put a tab in its thread's group.", { cause }),
        ),
      );

  const writeTabGroupExtension = Effect.gen(function* () {
    if (extensionWritten) return;
    yield* fileSystem.makeDirectory(tabGroupExtension, { recursive: true });
    for (const [name, content] of Object.entries(TAB_GROUP_EXTENSION)) {
      const file = path.join(tabGroupExtension, name);
      yield* typeof content === "string"
        ? fileSystem.writeFileString(file, content)
        : fileSystem.writeFile(file, content);
    }
    extensionWritten = true;
  }).pipe(
    Effect.catch((cause) =>
      Effect.logWarning("Browser Use could not write its tab group extension.", { cause }),
    ),
  );

  const adoptSession = (next: BrowserUseCdpSession, browser: BrowserDefinition) => {
    session = next;
    sessionBrowser = browser;
    connection = "connected";
    // The user closed one of the agent's tabs.
    next.transport.onDestroyed = (targetId) => {
      const tabId = tabIdOf(targetId);
      if (tabId !== undefined) forgetTab(tabId);
    };
    // A page the agent opened opened another, such as a sign-in popup.
    next.transport.onOpened = (targetId, openerId) => {
      const opener = tabIdOf(openerId);
      const threadId = opener === undefined ? undefined : tabs.get(opener)?.threadId;
      if (threadId === undefined || tabIdOf(targetId) !== undefined) return;
      addTab(threadId, targetId);
      runFork(groupTab(threadId, targetId, undefined));
    };
    next.browser.on("disconnected", () => {
      if (session !== next) return;
      session = undefined;
      connection = "idle";
    });
    // A connection the user allowed after the waiting call gave up still closes when idle.
    if (busy === 0) runFork(FiberHandle.run(idleDisconnect, disconnectWhenIdle));
  };

  const disconnectWhenIdle = Effect.sleep(IDLE_DISCONNECT).pipe(
    Effect.andThen(
      Effect.sync(() => {
        if (busy > 0) return;
        session?.close();
        session = undefined;
        connection = "idle";
      }),
    ),
  );

  /** Holds the connection open while `effect` runs, and closes it once Browser Use is idle. */
  const inUse = <A, E, R>(effect: Effect.Effect<A, E, R>) =>
    Effect.acquireUseRelease(
      Effect.andThen(
        Effect.sync(() => {
          busy += 1;
        }),
        FiberHandle.clear(idleDisconnect),
      ),
      () => effect,
      () =>
        Effect.suspend(() => {
          busy -= 1;
          return busy === 0 ? FiberHandle.run(idleDisconnect, disconnectWhenIdle) : Effect.void;
        }),
    );

  const connect = Effect.fn("BrowserUse.connect")(function* () {
    if (session !== undefined) return session;
    const found = yield* discover;
    const target = choose(found, yield* savedBrowser);
    if (target === undefined) return yield* noBrowser();
    if (!target.running) return yield* notRunning(target.definition);
    const endpoint = target.endpoint;
    if (endpoint === undefined) return yield* debuggingOff(target.definition);
    const browser = target.definition;
    yield* writeTabGroupExtension;
    const key = `${browser.id}:${endpoint.port}${endpoint.path}`;
    if (attempt === undefined || attempt.key !== key) {
      // The browser or its port changed since the last attempt, which nobody will answer now.
      attempt?.cancel();
      const socket = openCdpSocket(`ws://127.0.0.1:${endpoint.port}${endpoint.path}`);
      const connected = socket.ready.then(
        (open) => BrowserUseCdpSession.connect(open, NEW_TAB, tabGroupExtension),
        async () => {
          // Cancel answers the upgrade with a 403; a browser that stopped listening refuses it.
          throw (await probeDebugging(endpoint.port)) ? declined(browser) : debuggingOff(browser);
        },
      );
      const current = { key, connected, cancel: socket.cancel };
      attempt = current;
      connection = "waiting";
      connected.then(
        (next) => {
          if (attempt !== current) return next.close();
          attempt = undefined;
          adoptSession(next, browser);
        },
        (cause: unknown) => {
          if (attempt !== current) return;
          attempt = undefined;
          connection =
            isBrowserUseError(cause) && cause.reason === "declined" ? "declined" : "idle";
        },
      );
    }
    const pending = attempt;
    const connected = yield* Effect.tryPromise({
      try: () => pending.connected,
      catch: (cause) =>
        isBrowserUseError(cause)
          ? cause
          : failure(
              "actionFailed",
              `Could not attach to ${browser.name}: ${String(cause).split("\n")[0]}`,
            ),
    }).pipe(Effect.timeoutOption(ALLOW_WAIT));
    if (Option.isNone(connected)) return yield* waitingForAllow(browser);
    return connected.value;
  });

  const promise = <A>(run: () => Promise<A>) =>
    Effect.tryPromise({
      try: run,
      catch: (cause) =>
        session === undefined ? disconnected(sessionBrowser) : actionFailure(cause),
    });

  const describe = (tabId: string, own: OwnPage) =>
    promise(async () => ({
      tabId,
      url: ServerBrowserPage.withoutDataPayload(own.page.url()),
      title: await own.page.title(),
    }));

  /** Runs `use` on one of this thread's tabs, one action at a time per tab. */
  const withTab = <A>(
    threadId: ThreadId,
    requested: string | undefined,
    use: (own: OwnPage, tabId: string) => Effect.Effect<A, BrowserUseError>,
  ) =>
    inUse(
      Effect.gen(function* () {
        const tabId = requested ?? lastTab.get(threadId);
        const tab = tabId === undefined ? undefined : tabs.get(tabId);
        if (tabId === undefined || tab === undefined || tab.threadId !== threadId) {
          return yield* tabNotFound(requested);
        }
        const connected = yield* connect();
        const own = yield* Effect.tryPromise({
          try: () => connected.page(tab.targetId),
          catch: () => {
            forgetTab(tabId);
            return tabNotFound(tabId);
          },
        });
        lastTab.set(threadId, tabId);
        return yield* tab.lock.withPermits(1)(use(own, tabId));
      }),
    );

  const normalizeUrl = (url: string) =>
    Effect.try({
      try: () => normalizePreviewUrl(url),
      catch: () => failure("invalidInput", `Browser Use opens only http(s) URLs, not ${url}.`),
    });

  const goto = (own: OwnPage, url: string) =>
    promise(() =>
      own.page.goto(url, { waitUntil: "domcontentloaded", timeout: NAVIGATION_TIMEOUT_MS }),
    );

  const open: BrowserUse["Service"]["open"] = Effect.fn("BrowserUse.open")(
    function* (threadId, input) {
      const url = yield* normalizeUrl(input.url);
      return yield* inUse(
        Effect.gen(function* () {
          const connected = yield* connect();
          const own = yield* promise(() => connected.open("about:blank"));
          const tabId = addTab(threadId, own.targetId);
          yield* groupTab(threadId, own.targetId, input.group);
          yield* goto(own, url);
          return yield* describe(tabId, own);
        }),
      );
    },
  );

  const check: BrowserUse["Service"]["check"] = inUse(
    Effect.gen(function* () {
      const connected = yield* connect();
      const own = yield* promise(() => connected.open(CHECK_PAGE));
      const title = yield* promise(() => own.page.title());
      yield* promise(() => own.page.close());
      return { browserName: sessionBrowser?.name ?? "Browser", title };
    }),
  ).pipe(Effect.withSpan("BrowserUse.check"));

  const tabsOf: BrowserUse["Service"]["tabs"] = Effect.fn("BrowserUse.tabs")(function* (threadId) {
    return yield* inUse(
      Effect.gen(function* () {
        const connected = yield* connect();
        const targets = yield* promise(() => connected.transport.pageTargets());
        const alive = new Map(targets.map((target) => [target.targetId, target]));
        for (const [tabId, tab] of tabs) if (!alive.has(tab.targetId)) forgetTab(tabId);
        const agentTargets = new Set([...tabs.values()].map((tab) => tab.targetId));
        return {
          browser: sessionBrowser?.name ?? "Browser",
          tabs: [...tabs].flatMap(([tabId, tab]) => {
            const target = alive.get(tab.targetId);
            return tab.threadId === threadId && target
              ? [
                  {
                    tabId,
                    url: ServerBrowserPage.withoutDataPayload(target.url),
                    title: target.title,
                  },
                ]
              : [];
          }),
          userTabs: targets
            .filter((target) => !agentTargets.has(target.targetId))
            .map((target) => ({
              url: ServerBrowserPage.withoutDataPayload(target.url),
              title: target.title,
            })),
        };
      }),
    );
  });

  const act: BrowserUse["Service"]["act"] = Effect.fn("BrowserUse.act")(
    function* (threadId, tabId, action) {
      if (
        action.action === "upload" &&
        action.input.locator === undefined &&
        action.input.selector === undefined
      ) {
        return yield* failure("invalidInput", "upload needs `locator`: an <input type=file>.");
      }
      return yield* withTab(threadId, tabId, (own, id) =>
        Effect.gen(function* () {
          const before = new Set(tabs.keys());
          const selected = yield* promise(async () => {
            switch (action.action) {
              case "click":
                await ServerBrowserPage.click(own.page, action.input);
                return undefined;
              case "type":
                await ServerBrowserPage.type(own.page, action.input);
                return undefined;
              case "hover":
                await ServerBrowserPage.hover(own.page, action.input);
                return undefined;
              case "select":
                return (await ServerBrowserPage.select(own.page, action.input)).selected;
              case "drag":
                await ServerBrowserPage.drag(own.page, action.input);
                return undefined;
              case "upload":
                await ServerBrowserPage.setInputFiles(own.page, action.input);
                return undefined;
              case "press":
                await ServerBrowserPage.press(own.page, action.input);
                return undefined;
              case "scroll":
                await ServerBrowserPage.scroll(own.page, action.input);
                return undefined;
            }
          });
          const described = yield* describe(id, own);
          const openedIds = [...tabs].filter(
            ([newId, tab]) => !before.has(newId) && tab.threadId === threadId,
          );
          if (openedIds.length === 0 || session === undefined) {
            return { ...described, ...(selected === undefined ? {} : { selected }) };
          }
          const connected = session;
          const targets = yield* promise(() => connected.transport.pageTargets());
          const opened = openedIds.flatMap(([newId, tab]) => {
            const target = targets.find((candidate) => candidate.targetId === tab.targetId);
            return target
              ? [
                  {
                    tabId: newId,
                    url: ServerBrowserPage.withoutDataPayload(target.url),
                    title: target.title,
                  },
                ]
              : [];
          });
          return { ...described, ...(selected === undefined ? {} : { selected }), opened };
        }),
      );
    },
  );

  const openDebugging: BrowserUse["Service"]["openDebugging"] = Effect.fn(
    "BrowserUse.openDebugging",
  )(function* (browserId) {
    const browser = BROWSERS.find((candidate) => candidate.id === browserId);
    if (browser === undefined) return yield* noBrowser();
    const opener = browser.opener(host);
    let command: { readonly file: string; readonly args: ReadonlyArray<string> } | undefined;
    if (opener.macApp !== undefined) {
      command = { file: "open", args: ["-a", opener.macApp, browser.debuggingUrl] };
    } else {
      for (const executable of opener.executables) {
        if (yield* exists(executable)) {
          command = { file: executable, args: [browser.debuggingUrl] };
          break;
        }
      }
    }
    if (command === undefined) {
      return yield* failure(
        "noBrowser",
        `T3 Code could not find ${browser.name} to open ${browser.debuggingUrl}.`,
      );
    }
    const { file, args } = command;
    // The browser hands the URL to its running window and exits.
    yield* Effect.tryPromise({
      try: () => launchDetached(file, args),
      catch: () => failure("actionFailed", `T3 Code could not open ${browser.debuggingUrl}.`),
    });
  });

  return BrowserUse.of({
    status,
    openDebugging,
    check,
    tabs: tabsOf,
    open,
    navigate: Effect.fn("BrowserUse.navigate")(function* (threadId, input) {
      const url = yield* normalizeUrl(input.url);
      return yield* withTab(threadId, input.tabId, (own, tabId) =>
        goto(own, url).pipe(Effect.andThen(describe(tabId, own))),
      );
    }),
    snapshot: Effect.fn("BrowserUse.snapshot")(function* (threadId, input) {
      return yield* withTab(threadId, input.tabId, (own, tabId) => {
        const rendering = {
          page: own.page,
          cdp: own.cdp,
          renderScale: "display" as const,
          backgroundTab: true,
          consoleEntries: [],
          networkEntries: [],
          actionTimeline: [],
        };
        const summary = (captured: PreviewAutomationSnapshotMetadata) => ({
          tabId,
          url: captured.url,
          title: captured.title,
          loading: captured.loading,
          accessibilityTree: String(captured.accessibilityTree),
        });
        // A page still loading adds and drops frames, such as ads, faster than a snapshot reads
        // them. Trying again shortly saves the agent a round trip.
        const settled = <A>(capture: () => Promise<A>) =>
          promise(capture).pipe(
            Effect.retry({
              times: SNAPSHOT_ATTEMPTS - 1,
              while: (error) => error.detail === ServerBrowserPage.PAGE_CHANGED,
              schedule: Schedule.spaced(SNAPSHOT_RETRY),
            }),
          );
        return input.includeImage === true
          ? settled(() => ServerBrowserPage.snapshot(rendering)).pipe(
              Effect.map((captured) => ({
                ...summary(captured),
                screenshot: captured.screenshot,
              })),
            )
          : settled(() => ServerBrowserPage.snapshotMetadata(rendering)).pipe(Effect.map(summary));
      });
    }),
    act,
    waitFor: Effect.fn("BrowserUse.waitFor")(function* (threadId, input) {
      return yield* withTab(threadId, input.tabId, (own, tabId) =>
        promise(() => ServerBrowserPage.waitFor(own.page, input)).pipe(
          Effect.andThen(describe(tabId, own)),
        ),
      );
    }),
    evaluate: Effect.fn("BrowserUse.evaluate")(function* (threadId, input) {
      return yield* withTab(threadId, input.tabId, (own) =>
        promise(() => ServerBrowserPage.evaluate(own.cdp, input, EVALUATE_TIMEOUT_MS)).pipe(
          Effect.map((value) => ({ value: value ?? null })),
        ),
      );
    }),
    close: Effect.fn("BrowserUse.close")(function* (threadId, input) {
      return yield* withTab(threadId, input.tabId, (own, tabId) =>
        promise(() => own.page.close()).pipe(
          Effect.andThen(Effect.sync(() => forgetTab(tabId))),
          Effect.as({ closed: tabId }),
        ),
      );
    }),
  });
});

export const layer = Layer.effect(BrowserUse, make);
