// oxlint-disable effecttsgo/node-builtin-import, effecttsgo/global-timers -- Owns a CDP socket and Playwright objects outside the Effect runtime.
import * as NodeChildProcess from "node:child_process";
import * as NodeHttp from "node:http";
import * as NodeModule from "node:module";
import type {
  Browser,
  BrowserContext,
  CDPSession,
  ConnectOverCDPTransport,
  Page,
} from "playwright-core";

// Playwright needs its files on disk. createRequire also resolves it from a Node SEA executable.
const requirePlaywright = NodeModule.createRequire(import.meta.url);
const loadPlaywright = () =>
  requirePlaywright("playwright-core") as typeof import("playwright-core");

/**
 * Whether a browser answers on `port`. In the approval mode the `chrome://inspect` toggle starts,
 * `/json/version` is a 404; with `--remote-debugging-port` it is the version. Either is Chrome.
 */
export const probeDebugging = (port: number, timeoutMs = 1_500) =>
  new Promise<boolean>((resolve) => {
    const request = NodeHttp.get(
      { host: "127.0.0.1", port, path: "/json/version", timeout: timeoutMs },
      (response) => {
        response.resume();
        resolve(response.statusCode === 404 || response.statusCode === 200);
      },
    );
    request.on("timeout", () => request.destroy());
    request.on("error", () => resolve(false));
  });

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

export interface CdpSocket {
  send(text: string): void;
  close(): void;
  onmessage: ((text: string) => void) | undefined;
  onclose: (() => void) | undefined;
}

/**
 * Opens the browser's CDP socket. In approval mode the browser holds the upgrade until the user
 * answers its "Allow remote debugging?" dialog, and refuses it with a 403 on Cancel.
 */
export const openCdpSocket = (url: string) => {
  const webSocket = new WebSocket(url);
  let opened = false;
  const socket: CdpSocket = {
    send: (text) => webSocket.send(text),
    close: () => webSocket.close(),
    onmessage: undefined,
    onclose: undefined,
  };
  const ready = new Promise<CdpSocket>((resolve, reject) => {
    webSocket.addEventListener("open", () => {
      opened = true;
      resolve(socket);
    });
    webSocket.addEventListener("error", () => {
      if (!opened) reject(new Error("The browser refused the connection."));
    });
    webSocket.addEventListener("close", () => {
      if (!opened) reject(new Error("The browser closed the connection."));
      else socket.onclose?.();
    });
  });
  webSocket.addEventListener("message", (event) => socket.onmessage?.(String(event.data)));
  return { ready, cancel: () => webSocket.close() };
};

interface TargetInfo {
  readonly targetId: string;
  readonly type: string;
  readonly url: string;
  readonly title: string;
  readonly openerId?: string;
}

interface CdpMessage {
  readonly id?: number;
  readonly method?: string;
  readonly sessionId?: string;
  readonly params?: {
    readonly targetId?: string;
    readonly targetInfo?: TargetInfo;
    readonly url?: string;
  };
  readonly result?: { readonly sessionId?: string };
  readonly error?: { readonly message: string };
}

// Answered here and never sent: each would change the user's browser beyond Browser Use's tabs.
const ANSWERED_HERE = new Set([
  "Target.setAutoAttach",
  "Target.setDiscoverTargets",
  "Target.activateTarget",
  "Page.bringToFront",
  "Browser.close",
  "Browser.crash",
  "Browser.setDownloadBehavior",
  "Browser.grantPermissions",
  "Browser.resetPermissions",
  "Browser.setPermission",
]);

/**
 * Playwright's view of the user's browser: only the tabs Browser Use opened. Its usual root
 * auto-attach would attach to every tab the user has and pause each new one, so it never reaches
 * the browser, and Playwright may attach to or close only Browser Use's own targets.
 */
export class OwnTargetsTransport implements ConnectOverCDPTransport {
  onmessage?: (message: object) => void;
  onclose?: (reason?: string) => void;
  /** A tab Browser Use opened opened another; it is Browser Use's too. */
  onOpened: ((targetId: string, openerId: string) => void) | undefined;
  onDestroyed: ((targetId: string) => void) | undefined;
  readonly own = new Set<string>();
  /** Attached on this connection; Playwright fails on a second attach to one target. */
  readonly attached = new Set<string>();
  private readonly socket: CdpSocket;
  private readonly newTarget: (url: string) => object;
  private readonly calls = new Map<
    number,
    { readonly resolve: (result: unknown) => void; readonly reject: (error: Error) => void }
  >();
  // Above any id Playwright reaches in a session.
  private nextCallId = 1_000_000_000;
  private readonly rootRequests = new Map<number, string>();
  private readonly browserSessions = new Set<string>();

  constructor(socket: CdpSocket, newTarget: (url: string) => object) {
    this.socket = socket;
    this.newTarget = newTarget;
    socket.onmessage = (text) => this.receive(JSON.parse(text) as CdpMessage);
    socket.onclose = () => {
      for (const call of this.calls.values()) call.reject(new Error("The browser disconnected."));
      this.calls.clear();
      this.onclose?.();
    };
  }

  call<A>(method: string, params: object = {}, sessionId?: string): Promise<A> {
    const id = this.nextCallId++;
    return new Promise<A>((resolve, reject) => {
      this.calls.set(id, { resolve: (result) => resolve(result as A), reject });
      this.socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  }

  /** Opens a tab with `newTarget`'s placement and hands it to Playwright. */
  async openTarget(url: string) {
    const { targetId } = await this.call<{ targetId: string }>(
      "Target.createTarget",
      this.newTarget(url),
    );
    await this.attach(targetId);
    return targetId;
  }

  /** Chrome reports the attach before answering it, so Playwright has the page by the reply. */
  async attach(targetId: string) {
    this.own.add(targetId);
    if (this.attached.has(targetId)) return;
    this.attached.add(targetId);
    await this.call("Target.attachToTarget", { targetId, flatten: true }).catch(
      (cause: unknown) => {
        this.attached.delete(targetId);
        throw cause;
      },
    );
  }

  async pageTargets() {
    const { targetInfos } = await this.call<{ targetInfos: ReadonlyArray<TargetInfo> }>(
      "Target.getTargets",
    );
    return targetInfos.filter((target) => target.type === "page");
  }

  close() {
    this.socket.close();
  }

  send(message: object) {
    const { id, method, params, sessionId } = message as CdpMessage & { readonly id: number };
    const reply = (body: { readonly result: object } | { readonly error: object }) =>
      // Playwright's connection does not expect a reply inside its own send.
      queueMicrotask(() => this.onmessage?.({ id, ...(sessionId ? { sessionId } : {}), ...body }));
    if (method !== undefined && ANSWERED_HERE.has(method)) return reply({ result: {} });
    const browserLevel = sessionId === undefined || this.browserSessions.has(sessionId);
    if (browserLevel && method === "Target.createTarget") {
      this.openTarget(params?.url ?? "about:blank").then(
        (targetId) => reply({ result: { targetId } }),
        (cause: unknown) => reply({ error: { code: -32000, message: String(cause) } }),
      );
      return;
    }
    if (
      browserLevel &&
      (method === "Target.attachToTarget" || method === "Target.closeTarget") &&
      !this.own.has(params?.targetId ?? "")
    ) {
      return reply({ error: { code: -32000, message: "Browser Use only uses tabs it opened." } });
    }
    if (sessionId === undefined && method !== undefined) this.rootRequests.set(id, method);
    this.socket.send(JSON.stringify(message));
  }

  private receive(message: CdpMessage) {
    if (message.id !== undefined) {
      const call = this.calls.get(message.id);
      if (call) {
        this.calls.delete(message.id);
        if (message.error) call.reject(new Error(message.error.message));
        else call.resolve(message.result);
        return;
      }
      if (message.sessionId === undefined) {
        const method = this.rootRequests.get(message.id);
        this.rootRequests.delete(message.id);
        const browserSession = message.result?.sessionId;
        if (method === "Target.attachToBrowserTarget" && browserSession) {
          this.browserSessions.add(browserSession);
        }
      }
      this.onmessage?.(message);
      return;
    }
    if (message.sessionId === undefined) {
      const target = message.params?.targetInfo;
      switch (message.method) {
        case "Target.attachedToTarget":
          if (target && !this.own.has(target.targetId) && target.type !== "browser") return;
          break;
        case "Target.targetCreated":
          if (
            target?.type === "page" &&
            target.openerId !== undefined &&
            this.own.has(target.openerId) &&
            !this.own.has(target.targetId)
          ) {
            const openerId = target.openerId;
            this.attach(target.targetId).then(
              () => this.onOpened?.(target.targetId, openerId),
              () => this.own.delete(target.targetId),
            );
          }
          return;
        case "Target.targetInfoChanged":
          return;
        case "Target.targetDestroyed": {
          const targetId = message.params?.targetId;
          if (targetId === undefined) return;
          this.attached.delete(targetId);
          if (this.own.delete(targetId)) this.onDestroyed?.(targetId);
          return;
        }
      }
    }
    this.onmessage?.(message);
  }
}

// Chrome brings a tab a link opens to the front of the user's window; in the agent's tabs such a
// link loads in place instead. A script's window.open still opens a tab, which Browser Use adopts.
const SAME_TAB_LINKS = `document.addEventListener("click", (event) => {
  const link = event.target instanceof Element ? event.target.closest("a[target]") : null;
  if (link && link.target !== "_self" && link.target !== "_top") link.target = "_self";
}, true);`;

export interface OwnPage {
  readonly targetId: string;
  readonly page: Page;
  /** Kept open for the page's life: its focus emulation keeps a background tab rendering. */
  readonly cdp: CDPSession;
}

/** Playwright attached to the user's browser through `OwnTargetsTransport`. */
export class BrowserUseCdpSession {
  readonly browser: Browser;
  readonly context: BrowserContext;
  readonly transport: OwnTargetsTransport;
  private readonly pages = new Map<string, Promise<OwnPage>>();
  private readonly targetIds = new WeakMap<Page, string>();

  private constructor(browser: Browser, context: BrowserContext, transport: OwnTargetsTransport) {
    this.browser = browser;
    this.context = context;
    this.transport = transport;
  }

  static async connect(socket: CdpSocket, newTarget: (url: string) => object) {
    const transport = new OwnTargetsTransport(socket, newTarget);
    // Lets the transport see tabs that Browser Use's tabs open; Playwright never sees the rest.
    await transport.call("Target.setDiscoverTargets", { discover: true });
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

  get product() {
    return this.browser.version();
  }

  async open(url: string): Promise<OwnPage> {
    const page = await this.context.newPage();
    const own = await this.describe(page);
    this.pages.set(own.targetId, Promise.resolve(own));
    if (url !== "about:blank") await page.goto(url, { waitUntil: "domcontentloaded" });
    return own;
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
    await page.evaluate(SAME_TAB_LINKS).catch(() => undefined);
    page.once("close", () => this.pages.delete(targetInfo.targetId));
    return { targetId: targetInfo.targetId, page, cdp };
  }
}
