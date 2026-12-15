import type { BrowserUseBrowserId } from "@t3tools/contracts";
import type * as Path from "effect/Path";

/** Where a browser keeps its user data folder, which holds `DevToolsActivePort`. */
export interface HostPaths {
  readonly platform: NodeJS.Platform;
  readonly home: string;
  readonly environment: NodeJS.ProcessEnv;
  readonly path: Path.Path;
}

export interface BrowserDefinition {
  readonly id: BrowserUseBrowserId;
  readonly name: string;
  /** The page with "Allow remote debugging for this browser instance". */
  readonly debuggingUrl: string;
  readonly dataDirectory: (host: HostPaths) => string | undefined;
  /** How to open a URL in the running browser: `open -a` on macOS, its executable elsewhere. */
  readonly opener: (host: HostPaths) => {
    readonly macApp?: string;
    readonly executables: ReadonlyArray<string>;
  };
}

const linuxConfig = (host: HostPaths) => {
  // The XDG spec ignores an empty or relative XDG_CONFIG_HOME.
  const xdg = host.environment.XDG_CONFIG_HOME;
  return xdg !== undefined && host.path.isAbsolute(xdg)
    ? xdg
    : host.path.join(host.home, ".config");
};

const windowsRoots = (host: HostPaths) => ({
  local: host.environment.LOCALAPPDATA ?? host.path.join(host.home, "AppData", "Local"),
  programs: [
    host.environment.PROGRAMFILES,
    host.environment["PROGRAMFILES(X86)"],
    host.environment.LOCALAPPDATA,
  ].filter((root): root is string => root !== undefined),
});

const browser = (input: {
  readonly id: BrowserUseBrowserId;
  readonly name: string;
  readonly scheme: string;
  readonly mac?: { readonly data: ReadonlyArray<string>; readonly app: string };
  readonly linux?: {
    readonly data: ReadonlyArray<string>;
    readonly executables: ReadonlyArray<string>;
  };
  readonly windows?: {
    readonly data: ReadonlyArray<string>;
    readonly executable: ReadonlyArray<string>;
  };
}): BrowserDefinition => ({
  id: input.id,
  name: input.name,
  debuggingUrl: `${input.scheme}://inspect/#remote-debugging`,
  dataDirectory: (host) => {
    if (host.platform === "darwin" && input.mac)
      return host.path.join(host.home, "Library", "Application Support", ...input.mac.data);
    if (host.platform === "linux" && input.linux)
      return host.path.join(linuxConfig(host), ...input.linux.data);
    if (host.platform === "win32" && input.windows)
      return host.path.join(windowsRoots(host).local, ...input.windows.data);
    return undefined;
  },
  opener: (host) => {
    if (host.platform === "darwin" && input.mac) return { macApp: input.mac.app, executables: [] };
    if (host.platform === "linux" && input.linux) return { executables: input.linux.executables };
    if (host.platform === "win32" && input.windows) {
      const segments = input.windows.executable;
      return {
        executables: windowsRoots(host).programs.map((root) => host.path.join(root, ...segments)),
      };
    }
    return { executables: [] };
  },
});

/** In the order Browser Use prefers when several have remote debugging on. */
export const BROWSERS: ReadonlyArray<BrowserDefinition> = [
  browser({
    id: "chrome",
    name: "Chrome",
    scheme: "chrome",
    mac: { data: ["Google", "Chrome"], app: "Google Chrome" },
    linux: {
      data: ["google-chrome"],
      executables: [
        "/opt/google/chrome/chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/google-chrome",
      ],
    },
    windows: {
      data: ["Google", "Chrome", "User Data"],
      executable: ["Google", "Chrome", "Application", "chrome.exe"],
    },
  }),
  browser({
    id: "edge",
    name: "Microsoft Edge",
    scheme: "edge",
    mac: { data: ["Microsoft Edge"], app: "Microsoft Edge" },
    linux: { data: ["microsoft-edge"], executables: ["/opt/microsoft/msedge/msedge"] },
    windows: {
      data: ["Microsoft", "Edge", "User Data"],
      executable: ["Microsoft", "Edge", "Application", "msedge.exe"],
    },
  }),
  browser({
    id: "brave",
    name: "Brave",
    scheme: "brave",
    mac: { data: ["BraveSoftware", "Brave-Browser"], app: "Brave Browser" },
    linux: {
      data: ["BraveSoftware", "Brave-Browser"],
      executables: ["/opt/brave.com/brave/brave", "/usr/bin/brave-browser"],
    },
    windows: {
      data: ["BraveSoftware", "Brave-Browser", "User Data"],
      executable: ["BraveSoftware", "Brave-Browser", "Application", "brave.exe"],
    },
  }),
  browser({
    id: "chromium",
    name: "Chromium",
    scheme: "chrome",
    mac: { data: ["Chromium"], app: "Chromium" },
    linux: {
      data: ["chromium"],
      executables: ["/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/lib/chromium/chromium"],
    },
    windows: {
      data: ["Chromium", "User Data"],
      executable: ["Chromium", "Application", "chrome.exe"],
    },
  }),
  browser({
    id: "vivaldi",
    name: "Vivaldi",
    scheme: "vivaldi",
    mac: { data: ["Vivaldi"], app: "Vivaldi" },
    linux: { data: ["vivaldi"], executables: ["/opt/vivaldi/vivaldi"] },
    windows: {
      data: ["Vivaldi", "User Data"],
      executable: ["Vivaldi", "Application", "vivaldi.exe"],
    },
  }),
  browser({
    id: "helium",
    name: "Helium",
    scheme: "chrome",
    mac: { data: ["net.imput.helium"], app: "Helium" },
  }),
  browser({
    id: "chrome-beta",
    name: "Chrome Beta",
    scheme: "chrome",
    mac: { data: ["Google", "Chrome Beta"], app: "Google Chrome Beta" },
    linux: { data: ["google-chrome-beta"], executables: ["/opt/google/chrome-beta/chrome"] },
    windows: {
      data: ["Google", "Chrome Beta", "User Data"],
      executable: ["Google", "Chrome Beta", "Application", "chrome.exe"],
    },
  }),
  browser({
    id: "chrome-dev",
    name: "Chrome Dev",
    scheme: "chrome",
    mac: { data: ["Google", "Chrome Dev"], app: "Google Chrome Dev" },
    linux: {
      data: ["google-chrome-unstable"],
      executables: ["/opt/google/chrome-unstable/chrome"],
    },
    windows: {
      data: ["Google", "Chrome Dev", "User Data"],
      executable: ["Google", "Chrome Dev", "Application", "chrome.exe"],
    },
  }),
  browser({
    id: "chrome-canary",
    name: "Chrome Canary",
    scheme: "chrome",
    mac: { data: ["Google", "Chrome Canary"], app: "Google Chrome Canary" },
    windows: {
      data: ["Google", "Chrome SxS", "User Data"],
      executable: ["Google", "Chrome SxS", "Application", "chrome.exe"],
    },
  }),
];

/** `DevToolsActivePort`: the port on its first line and the browser socket's path on its second. */
export const parseDevToolsActivePort = (
  text: string,
): { readonly port: number; readonly path: string } | undefined => {
  const [rawPort, rawPath] = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
  const port = Number(rawPort);
  if (!Number.isInteger(port) || port <= 0 || port > 65_535) return undefined;
  if (rawPath === undefined || !/^\/devtools\/browser\/[\w-]+$/.test(rawPath)) return undefined;
  return { port, path: rawPath };
};

/** `SingletonLock` links to `<host>-<pid>` while the browser runs (macOS and Linux). */
export const singletonLockPid = (target: string): number | undefined => {
  const pid = Number(/-(\d+)$/.exec(target)?.[1]);
  return Number.isInteger(pid) && pid > 0 ? pid : undefined;
};
