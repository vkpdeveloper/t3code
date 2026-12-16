// oxlint-disable effecttsgo/node-builtin-import -- Owns the extension's socket outside the Effect runtime.
import * as NodeCrypto from "node:crypto";
import * as NodeNet from "node:net";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

import { EXTENSION_ICON } from "./extensionIcon.ts";
import { decodeFrame, encodeFrame, FrameReader } from "./nativeHost.ts";

/** Chrome's name for the extension's native messaging host. */
export const NATIVE_HOST = "codes.t3.browser_use";

// The public half of a key nobody keeps the private half of. It fixes the unpacked extension's
// id, which the host manifest names as the only extension allowed to start the host.
const EXTENSION_KEY =
  "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAzpCsn0eYvcfcJRrfN0LR/6yWd3FakRNaZ4M838QQqFElw1EaR4//AMZhzDALVipN/lI6VotIHZXxZ6uQbebJk7IN2o0HvaLMNe9J4CN3ST8rZiHSwFido8TQ0GZu9WtICjfoH9dcJnaNIPk7+5UyCURdPe5aEVN7u1rgRtLcAQBiCTendcobOvbcrAtvSdcZScM1pyC3SA3hFSO4Yq7GrMzVgjpck5yeJ60PIMX6UxhNQXEhHH/Rt2Ybf0mzNFnd9T/3fowRXspsJnc7cfPrW5QIaK9wYxNmxujtEa3FrH+irUfGOgpgKq6y5bFvD384Su6M2/7ipDEBra3lizhhbQIDAQAB";
export const EXTENSION_ID = "accbnlbcopemafaencpaahdimmckepmi";

/**
 * The extension's whole job: run the chrome.* calls T3 Code sends and pass back the debugger and
 * tab events, so everything Browser Use does is decided in T3 Code. Chrome stops an idle worker;
 * an open native port keeps it running, and the alarm starts it again while T3 Code is away.
 */
const WORKER = `// T3 Code: runs the chrome.* calls T3 Code's Browser Use sends over native messaging.
const HOST = "${NATIVE_HOST}";
const CALLS = new Set([
  "debugger.attach",
  "debugger.detach",
  "debugger.getTargets",
  "debugger.sendCommand",
  "tabGroups.get",
  "tabGroups.update",
  "tabs.create",
  "tabs.get",
  "tabs.group",
  "tabs.remove",
  "windows.create",
  "windows.get",
  "runtime.reload",
]);
const attached = new Set();
let port;

const send = (message) => {
  try {
    port?.postMessage(message);
  } catch {}
};

// T3 Code went away: let go of its tabs, which also hides the "started debugging" bar.
const detachAll = () => {
  for (const tabId of attached) chrome.debugger.detach({ tabId }).catch(() => {});
  attached.clear();
};

const run = async (api, args) => {
  if (api === "info") {
    return { version: chrome.runtime.getManifest().version, userAgent: navigator.userAgent };
  }
  if (!CALLS.has(api)) throw new Error("The T3 Code extension does not run " + api + ".");
  const [namespace, name] = api.split(".");
  // A session left from before T3 Code restarted would refuse the new one.
  if (api === "debugger.attach" && attached.has(args[0].tabId)) {
    await chrome.debugger.detach(args[0]).catch(() => {});
  }
  const result = await chrome[namespace][name](...args);
  if (api === "debugger.attach") attached.add(args[0].tabId);
  if (api === "debugger.detach") attached.delete(args[0].tabId);
  return result ?? null;
};

const connect = () => {
  if (port) return;
  port = chrome.runtime.connectNative(HOST);
  port.onDisconnect.addListener(() => {
    port = undefined;
    detachAll();
  });
  port.onMessage.addListener((message) => {
    if (message.reset) return detachAll();
    run(message.api, message.args ?? []).then(
      (result) => send({ id: message.id, result }),
      (error) => send({ id: message.id, error: String(error?.message ?? error) }),
    );
  });
};

chrome.debugger.onEvent.addListener((source, method, params) => {
  send({ event: "debugger.onEvent", args: [source, method, params ?? {}] });
});
chrome.debugger.onDetach.addListener((source, reason) => {
  attached.delete(source.tabId);
  send({ event: "debugger.onDetach", args: [source, reason] });
});
// A tab's openerTabId names the active tab; this names the tab whose page opened it.
chrome.webNavigation.onCreatedNavigationTarget.addListener(({ tabId, sourceTabId }) => {
  send({ event: "webNavigation.onCreatedNavigationTarget", args: [{ tabId, sourceTabId }] });
});
chrome.alarms.onAlarm.addListener(connect);
chrome.alarms.create("connect", { periodInMinutes: 0.5 });
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();
`;

/** Changes with the worker, so an installed extension reloads into a new T3 Code's version. */
export const EXTENSION_VERSION = `1.${NodeCrypto.createHash("sha256").update(WORKER).digest().readUInt16BE(0)}`;

/** The folder the user loads with "Load unpacked". */
export const EXTENSION_FILES: Readonly<Record<string, string | Uint8Array>> = {
  "manifest.json": JSON.stringify(
    {
      manifest_version: 3,
      name: "T3 Code",
      description: "Lets T3 Code's agents work in their own tabs in this browser.",
      version: EXTENSION_VERSION,
      key: EXTENSION_KEY,
      // Debugger sessions for cross-origin iframes.
      minimum_chrome_version: "125",
      icons: { "32": "icon.png" },
      action: { default_icon: { "32": "icon.png" }, default_title: "T3 Code" },
      permissions: ["debugger", "tabGroups", "webNavigation", "nativeMessaging", "alarms"],
      background: { service_worker: "worker.js" },
    },
    null,
    2,
  ),
  "worker.js": WORKER,
  "icon.png": EXTENSION_ICON,
};

/** Where Chrome finds the host: a launcher that starts T3 Code's executable as the host. */
export const hostManifest = (launcher: string) =>
  JSON.stringify(
    {
      name: NATIVE_HOST,
      description: "Connects the T3 Code extension to T3 Code.",
      path: launcher,
      type: "stdio",
      allowed_origins: [`chrome-extension://${EXTENSION_ID}/`],
    },
    null,
    2,
  );

const shellWord = (value: string) => `'${value.replaceAll("'", `'"'"'`)}'`;
// cmd.exe expands `%` even inside quotes; Windows paths cannot contain `"`.
const cmdWord = (value: string) => `"${value.replaceAll("%", "%%")}"`;

/** Runs `command` as the host. The desktop app's executable is Electron, which runs it as Node. */
export const hostLauncher = (windows: boolean, command: ReadonlyArray<string>) =>
  windows
    ? ["@echo off", 'set "ELECTRON_RUN_AS_NODE=1"', command.map(cmdWord).join(" "), ""].join("\r\n")
    : [
        "#!/bin/sh",
        "# Written by T3 Code: connects its browser extension to T3 Code.",
        `ELECTRON_RUN_AS_NODE=1 exec ${command.map(shellWord).join(" ")}`,
        "",
      ].join("\n");

export interface ExtensionInfo {
  readonly version: string;
  readonly userAgent: string;
}

type Listener = (event: string, args: ReadonlyArray<unknown>) => void;

interface ExtensionMessage {
  readonly browser?: string;
  readonly id?: number;
  readonly result?: unknown;
  readonly error?: string;
  readonly event?: string;
  readonly args?: ReadonlyArray<unknown>;
}

/** One browser's extension, through its host: chrome.* calls out, events in. */
export class ExtensionLink {
  /** The browser the host serves, from its first frame. */
  browser: string | undefined;
  info: ExtensionInfo | undefined;
  onHello: (() => void) | undefined;
  readonly closed: Promise<void>;
  private readonly socket: NodeNet.Socket;
  private readonly reader = new FrameReader();
  private readonly calls = new Map<
    number,
    { readonly resolve: (result: unknown) => void; readonly reject: (error: Error) => void }
  >();
  private readonly listeners = new Set<Listener>();
  private nextId = 1;
  private open = true;

  constructor(socket: NodeNet.Socket) {
    this.socket = socket;
    socket.on("data", (chunk: Buffer) => {
      for (const frame of this.reader.push(chunk)) {
        this.receive(decodeFrame(frame) as ExtensionMessage);
      }
    });
    socket.on("error", () => undefined);
    this.closed = new Promise((resolve) => {
      socket.on("close", () => {
        this.open = false;
        for (const call of this.calls.values()) {
          call.reject(new Error("The browser extension disconnected."));
        }
        this.calls.clear();
        resolve();
      });
    });
  }

  get isOpen() {
    return this.open;
  }

  call<A>(api: string, ...args: ReadonlyArray<unknown>): Promise<A> {
    if (!this.open) return Promise.reject(new Error("The browser extension disconnected."));
    const id = this.nextId++;
    return new Promise<A>((resolve, reject) => {
      this.calls.set(id, { resolve: (result) => resolve(result as A), reject });
      this.socket.write(encodeFrame({ id, api, args }));
    });
  }

  /** Every debugger and tab event the extension passes on; returns the unsubscribe. */
  subscribe(listener: Listener) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  close() {
    this.socket.destroy();
  }

  private receive(message: ExtensionMessage) {
    if (this.browser === undefined) {
      this.browser = message.browser ?? "";
      this.onHello?.();
      return;
    }
    if (message.id !== undefined) {
      const call = this.calls.get(message.id);
      this.calls.delete(message.id);
      if (message.error !== undefined) call?.reject(new Error(message.error));
      else call?.resolve(message.result);
      return;
    }
    if (message.event !== undefined) {
      for (const listener of this.listeners) listener(message.event, message.args ?? []);
    }
  }
}

/** Listens where the extension's host connects; each connection is one browser's extension. */
export const listenForExtension = (socketPath: string, onLink: (link: ExtensionLink) => void) =>
  new Promise<NodeNet.Server>((resolve, reject) => {
    const server = NodeNet.createServer((socket) => onLink(new ExtensionLink(socket)));
    server.once("error", reject);
    server.listen(socketPath, () => {
      server.off("error", reject);
      resolve(server);
    });
  });

export const closeServer = (server: NodeNet.Server) =>
  new Promise<void>((resolve) => server.close(() => resolve()));

/**
 * Where T3 Code listens for the host. A Unix socket path must stay under about 100 bytes, so a
 * long state folder's socket goes in the temp folder; Windows uses a named pipe.
 */
export const extensionSocketPath = (stateDir: string, platform: NodeJS.Platform) => {
  const hash = NodeCrypto.createHash("sha256").update(stateDir).digest("hex").slice(0, 16);
  if (platform === "win32") return `\\\\.\\pipe\\t3code-browser-use-${hash}`;
  const inState = NodePath.join(stateDir, "browser-use.sock");
  return Buffer.byteLength(inState) <= 100
    ? inState
    : NodePath.join(NodeOS.tmpdir(), `t3code-browser-use-${hash}.sock`);
};
