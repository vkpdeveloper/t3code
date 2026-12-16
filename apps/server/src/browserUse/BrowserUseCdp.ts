// oxlint-disable effecttsgo/node-builtin-import, effecttsgo/global-timers -- Owns Playwright objects outside the Effect runtime.
import * as NodeChildProcess from "node:child_process";
import * as NodeModule from "node:module";
import type {
  Browser,
  BrowserContext,
  CDPSession,
  ConnectOverCDPTransport,
  Page,
} from "playwright-core";

import type { ExtensionLink } from "./extension.ts";

/** What the transport uses of the extension's link. */
export type ExtensionCalls = Pick<ExtensionLink, "info" | "closed" | "call" | "subscribe">;

// Playwright needs its files on disk. createRequire also resolves it from a Node SEA executable.
const requirePlaywright = NodeModule.createRequire(import.meta.url);
const loadPlaywright = () =>
  requirePlaywright("playwright-core") as typeof import("playwright-core");

/** Starts `file` on its own, as a click in the user's desktop would; resolves once it started. */
export const launchDetached = (file: string, args: ReadonlyArray<string>) =>
  new Promise<void>((resolve, reject) => {
    const child = NodeChildProcess.spawn(file, [...args], { detached: true, stdio: "ignore" });
    child.once("error", reject);
    child.once("spawn", () => {
      child.unref();
      resolve();
    });
  });

/** Signal 0 checks a pid without signalling it; EPERM means it runs as another user. */
export const processAlive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (cause) {
    return (cause as NodeJS.ErrnoException).code === "EPERM";
  }
};

/** `chrome.debugger.getTargets()`: every tab, iframe and worker in the browser. */
interface DebuggerTarget {
  readonly id: string;
  readonly tabId?: number;
  readonly type: string;
  readonly url: string;
  readonly title: string;
}

interface Debuggee {
  readonly tabId: number;
  readonly sessionId?: string;
}

interface TargetInfo {
  readonly targetId: string;
  readonly type: string;
  readonly url: string;
  readonly title: string;
}

interface Request {
  readonly id: number;
  readonly method: string;
  readonly sessionId?: string;
  readonly params?: {
    readonly targetId?: string;
    readonly sessionId?: string;
  };
}

/** A session Playwright knows, on a tab Browser Use attached to. */
interface Session {
  readonly tabId: number;
  /** Chrome's session for an iframe or worker in the tab; unset for the tab itself. */
  readonly child?: string;
  /** The browser session that opened this extra session on a tab or iframe. */
  readonly openedBy?: string;
}

// Answered here and never sent: each would change the user's browser beyond Browser Use's tabs.
const ANSWERED_HERE = new Set([
  "Target.activateTarget",
  "Page.bringToFront",
  "Browser.close",
  "Browser.crash",
  "Browser.setDownloadBehavior",
  "Browser.grantPermissions",
  "Browser.resetPermissions",
  "Browser.setPermission",
]);

// A screencast's frames reach only the session that started it, as they would with a session
// of its own. Playwright's page session would otherwise take them as its own video's frames.
const SCREENCAST_EVENTS = new Set(["Page.screencastFrame", "Page.screencastVisibilityChanged"]);

const BROWSER_TARGET = {
  targetId: "browser",
  type: "browser",
  url: "",
  title: "",
  attached: true,
  canAccessOpener: false,
};

/** chrome.debugger reports a protocol error as its JSON; Playwright reads the message. */
const protocolError = (cause: unknown) => {
  const message = cause instanceof Error ? cause.message : String(cause);
  try {
    const parsed = JSON.parse(message) as { readonly code?: number; readonly message?: unknown };
    if (typeof parsed.message === "string") {
      return { code: parsed.code ?? -32000, message: parsed.message };
    }
  } catch {}
  return { code: -32000, message };
};

const debuggeeKey = (debuggee: Debuggee) => `${debuggee.tabId}/${debuggee.sessionId ?? ""}`;

export const TAB_GROUP_COLORS = [
  "blue",
  "red",
  "yellow",
  "green",
  "pink",
  "purple",
  "cyan",
  "orange",
] as const;

/**
 * Playwright's view of the user's browser through the T3 Code extension: only Browser Use's tabs.
 * chrome.debugger has no browser target, so this answers browser-wide commands itself, and Chrome
 * allows one session per tab, so Playwright's extra sessions on a tab or iframe share it.
 */
export class ExtensionTransport implements ConnectOverCDPTransport {
  onmessage?: (message: object) => void;
  onclose?: (reason?: string) => void;
  /** A tab Browser Use opened opened another; it is Browser Use's too. */
  onOpened: ((targetId: string, openerId: string) => void) | undefined;
  /** One of Browser Use's tabs closed. */
  onDestroyed: ((targetId: string) => void) | undefined;
  /** The user clicked Cancel on the browser's "started debugging" bar. */
  onCanceled: (() => void) | undefined;
  readonly own = new Set<string>();
  /** Attached tabs, with the session Playwright knows each by. */
  private readonly tabs = new Map<
    number,
    { readonly targetId: string; readonly sessionId: string }
  >();
  private readonly attaching = new Map<string, Promise<void>>();
  private readonly sessions = new Map<string, Session>();
  /** Iframes and workers in attached tabs, by target, with Chrome's session for each. */
  private readonly children = new Map<string, Debuggee>();
  private readonly browserSessions = new Set<string>();
  private readonly screencasts = new Map<string, string>();
  private readonly link: ExtensionCalls;
  private readonly unsubscribe: () => void;
  private nextSession = 1;
  private closed = false;

  constructor(link: ExtensionCalls) {
    this.link = link;
    this.unsubscribe = link.subscribe((event, args) => this.receive(event, args));
    void link.closed.then(() => this.shutDown());
  }

  send(message: object) {
    const request = message as Request;
    const { id, method, sessionId } = request;
    const answer = (result: Promise<unknown>) =>
      result.then(
        (value) => this.emit({ id, ...(sessionId ? { sessionId } : {}), result: value ?? {} }),
        (cause: unknown) =>
          this.emit({ id, ...(sessionId ? { sessionId } : {}), error: protocolError(cause) }),
      );
    // Playwright's connection does not expect a reply inside its own send.
    if (ANSWERED_HERE.has(method)) return void answer(Promise.resolve({}));
    if (sessionId === undefined || this.browserSessions.has(sessionId)) {
      return void answer(this.browserCommand(request));
    }
    const session = this.sessions.get(sessionId);
    if (session === undefined) {
      return void answer(Promise.reject(new Error(`Session ${sessionId} is closed.`)));
    }
    const debuggee: Debuggee = session.child
      ? { tabId: session.tabId, sessionId: session.child }
      : { tabId: session.tabId };
    if (method === "Page.startScreencast") this.screencasts.set(debuggeeKey(debuggee), sessionId);
    void answer(this.link.call("debugger.sendCommand", debuggee, method, request.params ?? {}));
  }

  close() {
    if (this.closed) return;
    // Letting go of the tabs hides the browser's "started debugging" bar.
    for (const tabId of this.tabs.keys()) {
      this.link.call("debugger.detach", { tabId }).catch(() => undefined);
    }
    this.shutDown();
  }

  /** Every tab in the browser, the user's included. */
  async pageTargets() {
    const targets = await this.targets();
    return targets
      .filter((target) => target.type === "page")
      .map((target) => ({ targetId: target.id, url: target.url, title: target.title }));
  }

  /**
   * Opens a background tab and hands it to Playwright. A tab for a group opens in the group's
   * window: moved there from another window, it would stop painting.
   */
  async openTarget(groupId: number | null = null) {
    const tab = await this.createTab(groupId);
    const targetId = await this.targetIdOf(tab.id);
    await this.attach(targetId);
    return targetId;
  }

  /** Attaches to one of Browser Use's tabs; Playwright has its page once this resolves. */
  attach(targetId: string, openerId?: string) {
    this.own.add(targetId);
    if ([...this.tabs.values()].some((tab) => tab.targetId === targetId)) return Promise.resolve();
    const pending = this.attaching.get(targetId) ?? this.attachTab(targetId, openerId);
    this.attaching.set(targetId, pending);
    return pending.finally(() => this.attaching.delete(targetId));
  }

  /**
   * Puts the tab in group `groupId`, or a new one made in the tab's window when the group is
   * gone, as when the user closed or ungrouped it. `title` renames an existing group. A tab in a
   * popup window stays there, ungrouped: moved, it stops painting.
   */
  async group(input: {
    readonly targetId: string;
    readonly groupId: number | null;
    readonly title: string;
    readonly rename: boolean;
    readonly color: (typeof TAB_GROUP_COLORS)[number];
  }) {
    const tabId = await this.tabIdOf(input.targetId);
    const { windowId } = await this.link.call<{ readonly windowId: number }>("tabs.get", tabId);
    const window = await this.link.call<{ readonly type: string }>("windows.get", windowId);
    if (window.type !== "normal") return null;
    const existing =
      input.groupId === null
        ? null
        : await this.link
            .call<{ readonly id: number; readonly title?: string }>("tabGroups.get", input.groupId)
            .catch(() => null);
    if (existing) {
      await this.link.call("tabs.group", { groupId: existing.id, tabIds: [tabId] });
      if (input.rename && existing.title !== input.title) {
        await this.link.call("tabGroups.update", existing.id, { title: input.title });
      }
      return existing.id;
    }
    const id = await this.link.call<number>("tabs.group", {
      tabIds: [tabId],
      createProperties: { windowId },
    });
    await this.link.call("tabGroups.update", id, { title: input.title, color: input.color });
    return id;
  }

  private async browserCommand(request: Request): Promise<unknown> {
    const targetId = request.params?.targetId;
    switch (request.method) {
      case "Browser.getVersion": {
        const userAgent = this.link.info?.userAgent ?? "";
        const version = /Chrome\/(\S+)/.exec(userAgent)?.[1] ?? "0.0.0.0";
        return { protocolVersion: "1.3", product: `Chrome/${version}`, revision: "", userAgent };
      }
      // Browser-wide, they would reach every tab the user has.
      case "Target.setAutoAttach":
      case "Target.setDiscoverTargets":
        return {};
      case "Target.getTargetInfo": {
        if (targetId === undefined) return { targetInfo: BROWSER_TARGET };
        const target = (await this.targets()).find((each) => each.id === targetId);
        if (target === undefined) throw new Error(`No target ${targetId}.`);
        return { targetInfo: { ...target, targetId: target.id } };
      }
      case "Target.getTargets":
        return {
          targetInfos: (await this.targets()).map((target) => ({ ...target, targetId: target.id })),
        };
      case "Target.attachToBrowserTarget": {
        const sessionId = `browser-${this.nextSession++}`;
        this.browserSessions.add(sessionId);
        return { sessionId };
      }
      case "Target.createTarget":
        return { targetId: await this.openTarget() };
      case "Target.attachToTarget":
        return { sessionId: await this.openSession(targetId ?? "", request.sessionId) };
      case "Target.detachFromTarget": {
        const sessionId = request.params?.sessionId;
        if (sessionId !== undefined && this.sessions.get(sessionId)?.openedBy !== undefined) {
          this.sessions.delete(sessionId);
        }
        return {};
      }
      case "Target.closeTarget": {
        if (targetId === undefined || !this.own.has(targetId)) throw this.refusal();
        await this.link.call("tabs.remove", await this.tabIdOf(targetId));
        return { success: true };
      }
      default:
        throw new Error(`Browser Use does not support ${request.method}.`);
    }
  }

  /** Playwright's `newCDPSession`, for one of Browser Use's tabs or an iframe in one. */
  private async openSession(targetId: string, openedBy: string | undefined) {
    if (this.own.has(targetId)) await this.attach(targetId);
    const tab = [...this.tabs].find(([, each]) => each.targetId === targetId);
    if (openedBy === undefined) {
      if (tab === undefined) throw this.refusal();
      return tab[1].sessionId;
    }
    const child = this.children.get(targetId);
    const shared: Session | undefined =
      tab !== undefined
        ? { tabId: tab[0], openedBy }
        : child?.sessionId !== undefined
          ? { tabId: child.tabId, child: child.sessionId, openedBy }
          : undefined;
    if (shared === undefined) throw this.refusal();
    const sessionId = `shared-${this.nextSession++}`;
    this.sessions.set(sessionId, shared);
    return sessionId;
  }

  private refusal() {
    return new Error("Browser Use only uses tabs it opened.");
  }

  private async attachTab(targetId: string, openerId: string | undefined) {
    const tabId = await this.tabIdOf(targetId);
    await this.link.call("debugger.attach", { tabId }, "1.3");
    const { targetInfo } = await this.link.call<{ readonly targetInfo: TargetInfo }>(
      "debugger.sendCommand",
      { tabId },
      "Target.getTargetInfo",
      {},
    );
    const sessionId = `tab-${this.nextSession++}`;
    this.tabs.set(tabId, { targetId, sessionId });
    this.sessions.set(sessionId, { tabId });
    this.emit({
      method: "Target.attachedToTarget",
      params: {
        sessionId,
        targetInfo: { ...targetInfo, attached: true, ...(openerId ? { openerId } : {}) },
        waitingForDebugger: false,
      },
    });
  }

  private async createTab(groupId: number | null) {
    const group =
      groupId === null
        ? null
        : await this.link
            .call<{ readonly windowId: number }>("tabGroups.get", groupId)
            .catch(() => null);
    try {
      return await this.link.call<{ readonly id: number }>("tabs.create", {
        url: "about:blank",
        active: false,
        ...(group ? { windowId: group.windowId } : {}),
      });
    } catch {
      // With no window open, as macOS allows, the tab needs a window of its own.
      const window = await this.link.call<{ readonly tabs?: ReadonlyArray<{ id: number }> }>(
        "windows.create",
        { url: "about:blank", focused: false },
      );
      const tab = window.tabs?.[0];
      if (tab === undefined) throw new Error("The browser did not open a window.");
      return tab;
    }
  }

  private targets() {
    return this.link.call<ReadonlyArray<DebuggerTarget>>("debugger.getTargets");
  }

  private async tabIdOf(targetId: string) {
    const attached = [...this.tabs].find(([, tab]) => tab.targetId === targetId)?.[0];
    if (attached !== undefined) return attached;
    const tabId = (await this.targets()).find((target) => target.id === targetId)?.tabId;
    if (tabId === undefined) throw new Error("The tab is gone.");
    return tabId;
  }

  private async targetIdOf(tabId: number) {
    // Chrome lists a new tab's target a moment after it makes the tab.
    for (let attempt = 0; attempt < 20; attempt += 1) {
      const target = (await this.targets()).find((each) => each.tabId === tabId);
      if (target !== undefined) return target.id;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    throw new Error("The new tab did not answer.");
  }

  private receive(event: string, args: ReadonlyArray<unknown>) {
    switch (event) {
      case "debugger.onEvent": {
        const [source, method, params] = args as [Debuggee, string, Record<string, unknown>];
        return this.debuggerEvent(source, method, params);
      }
      case "debugger.onDetach": {
        const [source, reason] = args as [Debuggee, string];
        return this.detached(source.tabId, reason);
      }
      case "webNavigation.onCreatedNavigationTarget": {
        const [tab] = args as [{ readonly tabId: number; readonly sourceTabId: number }];
        const opener = this.tabs.get(tab.sourceTabId);
        if (opener === undefined || !this.own.has(opener.targetId)) return;
        void this.targetIdOf(tab.tabId)
          .then(async (targetId) => {
            if (this.own.has(targetId)) return;
            await this.attach(targetId, opener.targetId);
            this.onOpened?.(targetId, opener.targetId);
          })
          .catch(() => undefined);
      }
    }
  }

  private debuggerEvent(source: Debuggee, method: string, params: Record<string, unknown>) {
    const tab = this.tabs.get(source.tabId);
    if (tab === undefined) return;
    if (method === "Target.attachedToTarget") {
      const child = params as { sessionId: string; targetInfo: TargetInfo };
      this.sessions.set(child.sessionId, { tabId: source.tabId, child: child.sessionId });
      this.children.set(child.targetInfo.targetId, {
        tabId: source.tabId,
        sessionId: child.sessionId,
      });
    } else if (method === "Target.detachedFromTarget") {
      const child = params as { sessionId: string; targetId?: string };
      this.closeSessions((session) => session.child === child.sessionId);
      if (child.targetId !== undefined) this.children.delete(child.targetId);
    }
    const sessionId = SCREENCAST_EVENTS.has(method)
      ? (this.screencasts.get(debuggeeKey(source)) ?? source.sessionId ?? tab.sessionId)
      : (source.sessionId ?? tab.sessionId);
    this.emit({ method, params, sessionId });
  }

  private detached(tabId: number, reason: string) {
    const tab = this.tabs.get(tabId);
    if (tab === undefined) return;
    this.tabs.delete(tabId);
    this.closeSessions((session) => session.tabId === tabId);
    for (const [targetId, child] of this.children) {
      if (child.tabId === tabId) this.children.delete(targetId);
    }
    for (const key of this.screencasts.keys()) {
      if (key.startsWith(`${tabId}/`)) this.screencasts.delete(key);
    }
    this.emit({
      method: "Target.detachedFromTarget",
      params: { sessionId: tab.sessionId, targetId: tab.targetId },
    });
    if (reason === "target_closed" && this.own.delete(tab.targetId)) {
      this.onDestroyed?.(tab.targetId);
    }
    if (reason === "canceled_by_user") this.onCanceled?.();
  }

  /** Drops sessions; Playwright closes each extra one when its browser session reports it. */
  private closeSessions(matches: (session: Session) => boolean) {
    for (const [sessionId, session] of this.sessions) {
      if (!matches(session)) continue;
      this.sessions.delete(sessionId);
      if (session.openedBy !== undefined) {
        this.emit({
          method: "Target.detachedFromTarget",
          sessionId: session.openedBy,
          params: { sessionId },
        });
      }
    }
  }

  private emit(message: object) {
    if (!this.closed) this.onmessage?.(message);
  }

  private shutDown() {
    if (this.closed) return;
    this.closed = true;
    this.unsubscribe();
    this.tabs.clear();
    this.sessions.clear();
    this.onclose?.();
  }
}

// Chrome brings a tab a link opens to the front of the user's window; in the agent's tabs such a
// link loads in place instead. A script's window.open still opens a tab, which Browser Use adopts.
const SAME_TAB_LINKS = `document.addEventListener("click", (event) => {
  const link = event.target instanceof Element ? event.target.closest("a[target]") : null;
  if (link && link.target !== "_self" && link.target !== "_top") link.target = "_self";
}, true);`;

const CURRENT_DOCUMENT_MS = 5_000;

export interface OwnPage {
  readonly targetId: string;
  readonly page: Page;
  /** Kept open for the page's life: its focus emulation keeps a background tab rendering. */
  readonly cdp: CDPSession;
}

/** Playwright attached to the user's browser through `ExtensionTransport`. */
export class BrowserUseCdpSession {
  readonly browser: Browser;
  readonly context: BrowserContext;
  readonly transport: ExtensionTransport;
  private readonly pages = new Map<string, Promise<OwnPage>>();
  private readonly targetIds = new WeakMap<Page, string>();

  private constructor(browser: Browser, context: BrowserContext, transport: ExtensionTransport) {
    this.browser = browser;
    this.context = context;
    this.transport = transport;
  }

  static async connect(link: ExtensionLink) {
    const transport = new ExtensionTransport(link);
    const { chromium } = loadPlaywright();
    // noDefaults leaves the user's downloads, focus and media settings as they are.
    const browser = await chromium.connectOverCDP(transport, { noDefaults: true, isLocal: true });
    const context = browser.contexts()[0];
    if (context === undefined) {
      transport.close();
      throw new Error("The browser has no default profile to open tabs in.");
    }
    return new BrowserUseCdpSession(browser, context, transport);
  }

  /** A new background tab, in tab group `groupId`'s window when it has one. */
  async open(groupId: number | null): Promise<OwnPage> {
    return this.page(await this.transport.openTarget(groupId));
  }

  /** The page of a tab Browser Use opened, attaching again after a reconnect. */
  page(targetId: string): Promise<OwnPage> {
    const known = this.pages.get(targetId);
    if (known) return known;
    const adopted = this.adopt(targetId);
    this.pages.set(targetId, adopted);
    adopted.catch(() => this.pages.delete(targetId));
    return adopted;
  }

  forget(targetId: string) {
    this.pages.delete(targetId);
  }

  close() {
    // Not `browser.close()`: Playwright would close the pages it knows, Browser Use's open tabs.
    this.transport.close();
  }

  private async adopt(targetId: string) {
    const arrived = this.pageWithTarget(targetId);
    // A tab one of Browser Use's tabs opened is attached already, when Chrome reported it.
    await this.transport.attach(targetId);
    return this.describe(await arrived);
  }

  private pageWithTarget(targetId: string) {
    return new Promise<Page>((resolve, reject) => {
      let found = false;
      const timer = setTimeout(() => {
        this.context.off("page", consider);
        reject(new Error("The tab did not answer."));
      }, 10_000);
      const consider = (page: Page) => {
        void this.targetIdOf(page).then(
          (id) => {
            if (found || id !== targetId) return;
            found = true;
            clearTimeout(timer);
            this.context.off("page", consider);
            resolve(page);
          },
          () => undefined,
        );
      };
      this.context.on("page", consider);
      for (const page of this.context.pages()) consider(page);
    });
  }

  private async targetIdOf(page: Page) {
    const known = this.targetIds.get(page);
    if (known !== undefined) return known;
    const cdp = await this.context.newCDPSession(page);
    try {
      const { targetInfo } = await cdp.send("Target.getTargetInfo");
      this.targetIds.set(page, targetInfo.targetId);
      return targetInfo.targetId;
    } finally {
      await cdp.detach().catch(() => undefined);
    }
  }

  private async describe(page: Page): Promise<OwnPage> {
    const cdp = await this.context.newCDPSession(page);
    const { targetInfo } = await cdp.send("Target.getTargetInfo");
    this.targetIds.set(page, targetInfo.targetId);
    // Chrome counts the emulation as a capture, so a hidden or minimized tab keeps painting and
    // runs animation frames, which Playwright's actionability checks wait on.
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await page.addInitScript(SAME_TAB_LINKS);
    // The init script covers the next document; a page stuck loading must not hold the call.
    await Promise.race([
      page.evaluate(SAME_TAB_LINKS).catch(() => undefined),
      new Promise((resolve) => setTimeout(resolve, CURRENT_DOCUMENT_MS)),
    ]);
    page.once("close", () => this.pages.delete(targetInfo.targetId));
    return { targetId: targetInfo.targetId, page, cdp };
  }
}
