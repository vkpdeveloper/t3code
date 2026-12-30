import type { ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  type BrowserUseActResult,
  type BrowserUseBrowserId,
  type BrowserUseCheckResult,
  type BrowserUseCloseInput,
  type BrowserUseCloseResult,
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
} from "@t3tools/contracts/browserUse";
import type {
  PreviewAutomationActInputs,
  PreviewAutomationEvaluateInput,
  PreviewAutomationSnapshotMetadata,
  PreviewAutomationWaitForInput,
} from "@t3tools/contracts/previewAutomation";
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
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";

import * as ServerConfig from "../config.ts";
import * as ServerBrowserPage from "../preview/ServerBrowserPage.ts";
import { BrowserControlInterrupted } from "../preview/SessionControl.ts";
import * as ProcessRunner from "../processRunner.ts";
import * as ServerSettings from "../serverSettings.ts";
import { BROWSERS, type BrowserDefinition, type HostPaths, singletonLockPid } from "./browsers.ts";
import {
  BrowserUseCdpSession,
  launchDetached,
  type OwnPage,
  processAlive,
  TAB_GROUP_COLORS,
} from "./BrowserUseCdp.ts";
import {
  closeServer,
  EXTENSION_FILES,
  EXTENSION_VERSION,
  type ExtensionInfo,
  type ExtensionLink,
  extensionSocketPath,
  hostLauncher,
  hostManifest,
  listenForExtension,
  NATIVE_HOST,
} from "./extension.ts";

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
    /** What setup shows: each installed browser and whether its T3 Code extension is connected. */
    readonly status: Effect.Effect<BrowserUseStatus>;
    /** Opens the browser's extensions page on the machine that runs T3 Code. */
    readonly openExtensions: (browser: BrowserUseBrowserId) => Effect.Effect<void, BrowserUseError>;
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

// Long enough for a slow model's pause between calls, short enough that the browser's "started
// debugging this browser" bar goes away soon after the agent stops. Taking the tabs back is silent.
const IDLE_DISCONNECT = "2 minutes";
// The extension connects a moment after its browser starts.
const LINK_WAIT_ATTEMPTS = 20;
const LINK_WAIT = "250 millis";
const NAVIGATION_TIMEOUT_MS = 30_000;
const SNAPSHOT_ATTEMPTS = 3;
const SNAPSHOT_RETRY = "400 millis";
const EVALUATE_TIMEOUT_MS = 15_000;
// Written into a blank tab: Chrome refuses an extension's navigation to a data: URL.
const CHECK_PAGE = "<title>T3 Code</title>";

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
const noExtension = (browser: BrowserDefinition) =>
  failure(
    "noExtension",
    `The T3 Code extension is not connected in ${browser.name}. Ask the user to finish Browser Use setup in T3 Code's settings, which installs it, then try again. ${NO_SUBSTITUTE}`,
  );
const stopped = (browser: BrowserDefinition | undefined) =>
  failure(
    "stopped",
    `The user clicked Cancel on ${browser?.name ?? "the browser"}'s "T3 Code started debugging this browser" bar, which stops Browser Use. Ask them whether to continue; if they say yes, try again. ${NO_SUBSTITUTE}`,
  );
const disconnected = (browser: BrowserDefinition | undefined) =>
  failure("disconnected", `${browser?.name ?? "The browser"} closed the connection. Try again.`);
const tabNotFound = (tabId: string | undefined) =>
  failure(
    "tabNotFound",
    tabId === undefined
      ? "You have no Browser Use tab in this thread. Open one with browser_use_open."
      : `Browser Use tab ${tabId} is not open in this thread. Call browser_use_tabs, or open one with browser_use_open.`,
  );

const isBrowserControlInterrupted = Schema.is(BrowserControlInterrupted);

/** A page action's failure, with Playwright's reason. */
const actionFailure = (cause: unknown) => {
  // The shared page helpers name the preview tools here, which cannot reach the user's own browser.
  if (isBrowserControlInterrupted(cause) && cause.reason === "dialogPending") {
    return failure(
      "actionFailed",
      "The page opened a dialog that is waiting for an answer. Ask the user to answer it in their browser, then try again.",
    );
  }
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
  const runner = yield* ProcessRunner.ProcessRunner;
  const platform = yield* HostProcess.Platform;
  const host: HostPaths = {
    platform,
    home: yield* HostProcess.HomeDirectory,
    environment: yield* HostProcess.Environment,
    path,
  };
  /** T3 Code's own executable starts the host: Node with its entry script, or a single executable. */
  const hostCommand = [
    yield* HostProcess.ExecutablePath,
    ...((yield* HostProcess.IsExecutable) ? [] : [(yield* HostProcess.Arguments)[1] ?? ""]),
    "__browser-host",
  ];
  const extensionFolder = path.join(serverConfig.stateDir, "browser-extension");
  const hostFolder = path.join(serverConfig.stateDir, "browser-extension-host");
  const socketPath = extensionSocketPath(serverConfig.stateDir, platform);
  const idleDisconnect = yield* FiberHandle.make();
  const runFork = Effect.runForkWith(yield* Effect.context<never>());

  let session: BrowserUseCdpSession | undefined;
  let sessionBrowser: BrowserDefinition | undefined;
  const connecting = Semaphore.makeUnsafe(1);
  /** Cancel on the browser's bar stops the agent's next step, which asks the user first. */
  let canceled = false;
  let busy = 0;
  let nextTab = 1;
  const tabs = new Map<string, AgentTab>();
  const lastTab = new Map<ThreadId, string>();
  /** Each thread's tab group in the browser, and the name its agent gave it. */
  const groups = new Map<ThreadId, { id: number | null; title: string }>();
  const grouping = Semaphore.makeUnsafe(1);
  /** Each browser's connected extension. */
  const links = new Map<BrowserUseBrowserId, ExtensionLink>();
  const openLinks = new Set<ExtensionLink>();
  const reloaded = new Set<BrowserUseBrowserId>();
  // One install at a time: Chrome disables an extension it reloads from a half-written folder.
  const installing = Semaphore.makeUnsafe(1);
  let installed = false;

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
    const running = links.has(definition.id) || (yield* isRunning(dataDirectory));
    return [{ definition, running }];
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
    found.find((browser) => links.has(browser.definition.id)) ??
    found.find((browser) => browser.running) ??
    found[0];

  /** Tells one installed browser where the host is. */
  const registerHost = Effect.fn("BrowserUse.registerHost")(function* (
    definition: BrowserDefinition,
    registryKeys: Set<string>,
  ) {
    const dataDirectory = definition.dataDirectory(host);
    const location = definition.nativeMessaging(host);
    if (location === undefined || dataDirectory === undefined) return;
    if (!(yield* exists(dataDirectory))) return;
    const windows = host.platform === "win32";
    const launcher = path.join(hostFolder, windows ? `${definition.id}.bat` : definition.id);
    yield* fileSystem.writeFileString(
      launcher,
      hostLauncher(windows, [...hostCommand, socketPath, definition.id]),
    );
    if (!windows) yield* fileSystem.chmod(launcher, 0o755);
    if ("folder" in location) {
      yield* fileSystem.makeDirectory(location.folder, { recursive: true });
      yield* fileSystem.writeFileString(
        path.join(location.folder, `${NATIVE_HOST}.json`),
        hostManifest(launcher),
      );
      return;
    }
    // Chrome's channels share one key on Windows; the first one installed names the browser.
    if (registryKeys.has(location.registryKey)) return;
    registryKeys.add(location.registryKey);
    const manifest = path.join(hostFolder, `${definition.id}.json`);
    yield* fileSystem.writeFileString(manifest, hostManifest(launcher));
    const key = `HKCU\\${location.registryKey}\\${NATIVE_HOST}`;
    yield* runner.run({
      command: "reg",
      args: ["add", key, "/ve", "/t", "REG_SZ", "/d", manifest, "/f"],
      timeout: "10 seconds",
    });
  });

  /**
   * Writes the extension's folder, for the user to load, and registers its host with each
   * installed browser. Once per run: it is the same until T3 Code updates.
   */
  const install = Effect.gen(function* () {
    if (installed) return;
    yield* fileSystem.makeDirectory(extensionFolder, { recursive: true });
    for (const [name, content] of Object.entries(EXTENSION_FILES)) {
      const file = path.join(extensionFolder, name);
      yield* typeof content === "string"
        ? fileSystem.writeFileString(file, content)
        : fileSystem.writeFile(file, content);
    }
    yield* fileSystem.makeDirectory(hostFolder, { recursive: true });
    const registryKeys = new Set<string>();
    for (const definition of BROWSERS) yield* registerHost(definition, registryKeys);
    installed = true;
  }).pipe(
    installing.withPermits(1),
    Effect.catch((cause) =>
      Effect.logWarning("Browser Use could not install its browser extension.", { cause }),
    ),
    Effect.withSpan("BrowserUse.install"),
  );

  /** A host connected: learn which browser and extension version it serves. */
  const welcome = Effect.fn("BrowserUse.welcome")(
    function* (link: ExtensionLink) {
      const browser = BROWSERS.find((definition) => definition.id === link.browser);
      if (browser === undefined) return link.close();
      const ask = <A>(api: string) =>
        Effect.tryPromise({
          try: () => link.call<A>(api),
          catch: (cause) => failure("disconnected", String(cause)),
        });
      link.info = yield* ask<ExtensionInfo>("info");
      // An extension from an earlier T3 Code reloads from its folder, rewritten for this one.
      if (link.info.version !== EXTENSION_VERSION && !reloaded.has(browser.id)) {
        reloaded.add(browser.id);
        yield* install;
        yield* ask("runtime.reload").pipe(Effect.ignore);
        return;
      }
      if (link.isOpen) links.set(browser.id, link);
    },
    (effect, link) => effect.pipe(Effect.catch(() => Effect.sync(() => link.close()))),
  );

  const onLink = (link: ExtensionLink) => {
    openLinks.add(link);
    link.onHello = () => runFork(welcome(link));
    void link.closed.then(() => {
      openLinks.delete(link);
      for (const [browser, current] of links) if (current === link) links.delete(browser);
    });
  };

  // A socket left by a T3 Code that stopped without removing it refuses the new listener.
  if (host.platform !== "win32") yield* fileSystem.remove(socketPath).pipe(Effect.ignore);
  yield* Effect.acquireRelease(
    Effect.tryPromise({
      try: () => listenForExtension(socketPath, onLink),
      catch: (cause) => failure("actionFailed", String(cause)),
    }),
    (server) =>
      Effect.promise(() => {
        // The hosts stay connected; closing waits for every connection to end.
        for (const link of openLinks) link.close();
        return closeServer(server);
      }),
  ).pipe(
    Effect.catch((cause) =>
      Effect.logWarning("Browser Use could not listen for its browser extension.", { cause }),
    ),
  );

  const enabled = yield* settings.getSettings.pipe(
    Effect.map((current) => current.enableBrowserUse),
    Effect.orElseSucceed(() => false),
  );
  // Rewrites an updated T3 Code's extension and host, so the installed extension follows it.
  if (enabled) runFork(install);

  const status: BrowserUse["Service"]["status"] = Effect.gen(function* () {
    // Setup is open: the extension's folder must be there to load.
    yield* install;
    const found = yield* discover;
    return {
      browsers: found.map(({ definition, running }) => ({
        id: definition.id,
        name: definition.name,
        running,
        extension: links.has(definition.id),
        extensionsUrl: definition.extensionsUrl,
      })),
      active: choose(found, yield* savedBrowser)?.definition.id ?? null,
      extensionFolder,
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
              connected.transport.group({
                targetId,
                groupId: current?.id ?? null,
                title,
                rename: name !== undefined,
                color: groupColor(threadId),
              }),
            catch: (cause) => failure("actionFailed", String(cause)),
          });
          if (id !== null) groups.set(threadId, { id, title });
        }),
      )
      .pipe(
        Effect.catch((cause) =>
          Effect.logWarning("Browser Use could not put a tab in its thread's group.", { cause }),
        ),
      );

  const adoptSession = (next: BrowserUseCdpSession, browser: BrowserDefinition) => {
    session = next;
    sessionBrowser = browser;
    next.transport.onCanceled = () => {
      canceled = true;
    };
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
      if (session === next) session = undefined;
    });
  };

  const disconnectWhenIdle = Effect.sleep(IDLE_DISCONNECT).pipe(
    Effect.andThen(
      Effect.sync(() => {
        if (busy > 0) return;
        session?.close();
        session = undefined;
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

  const waitForLink = Effect.fn("BrowserUse.waitForLink")(function* (browser: BrowserUseBrowserId) {
    for (let attempt = 0; attempt < LINK_WAIT_ATTEMPTS; attempt += 1) {
      const link = links.get(browser);
      if (link !== undefined) return link;
      yield* Effect.sleep(LINK_WAIT);
    }
    return links.get(browser);
  });

  const connect = Effect.fn("BrowserUse.connect")(function* () {
    if (canceled) {
      canceled = false;
      return yield* stopped(sessionBrowser);
    }
    if (session !== undefined) return session;
    return yield* connecting.withPermits(1)(
      Effect.gen(function* () {
        if (session !== undefined) return session;
        yield* install;
        const target = choose(yield* discover, yield* savedBrowser);
        if (target === undefined) return yield* noBrowser();
        const browser = target.definition;
        const link = target.running ? yield* waitForLink(browser.id) : undefined;
        if (link === undefined) {
          return yield* target.running ? noExtension(browser) : notRunning(browser);
        }
        const next = yield* Effect.tryPromise({
          try: () => BrowserUseCdpSession.connect(link),
          catch: (cause) =>
            failure(
              "actionFailed",
              `Could not attach to ${browser.name}: ${String(cause).split("\n")[0]}`,
            ),
        });
        adoptSession(next, browser);
        return next;
      }),
    );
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
          const group = groups.get(threadId)?.id ?? null;
          const own = yield* promise(() => connected.open(group));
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
      // The user asked for this, so a Cancel before it no longer stands.
      canceled = false;
      const connected = yield* connect();
      const own = yield* promise(() => connected.open(null));
      yield* promise(() => own.page.setContent(CHECK_PAGE));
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
                await ServerBrowserPage.scroll(own.page, action.input, EVALUATE_TIMEOUT_MS);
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

  const openExtensions: BrowserUse["Service"]["openExtensions"] = Effect.fn(
    "BrowserUse.openExtensions",
  )(function* (browserId) {
    const browser = BROWSERS.find((candidate) => candidate.id === browserId);
    if (browser === undefined) return yield* noBrowser();
    const opener = browser.opener(host);
    let command: { readonly file: string; readonly args: ReadonlyArray<string> } | undefined;
    if (opener.macApp !== undefined) {
      command = { file: "open", args: ["-a", opener.macApp, browser.extensionsUrl] };
    } else {
      for (const executable of opener.executables) {
        if (yield* exists(executable)) {
          command = { file: executable, args: [browser.extensionsUrl] };
          break;
        }
      }
    }
    if (command === undefined) {
      return yield* failure(
        "noBrowser",
        `T3 Code could not find ${browser.name} to open ${browser.extensionsUrl}.`,
      );
    }
    const { file, args } = command;
    // The browser hands the URL to its running window and exits.
    yield* Effect.tryPromise({
      try: () => launchDetached(file, args),
      catch: () => failure("actionFailed", `T3 Code could not open ${browser.extensionsUrl}.`),
    });
  });

  return BrowserUse.of({
    status,
    openExtensions,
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
          zoomFactor: 1,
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
        promise(() =>
          ServerBrowserPage.evaluate(own.page, own.cdp, input, EVALUATE_TIMEOUT_MS),
        ).pipe(Effect.map((value) => ({ value: value ?? null }))),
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

export const layer = Layer.effect(BrowserUse, make).pipe(Layer.provide(ProcessRunner.layer));
