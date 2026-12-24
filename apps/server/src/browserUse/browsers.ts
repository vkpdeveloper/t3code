import type { BrowserUseBrowserId } from "@t3tools/contracts/browserUse";
import type * as Path from "effect/Path";

/** Where a browser keeps its user data folder. */
export interface HostPaths {
  readonly platform: NodeJS.Platform;
  readonly home: string;
  readonly environment: NodeJS.ProcessEnv;
  readonly path: Path.Path;
}

export interface BrowserDefinition {
  readonly id: BrowserUseBrowserId;
  readonly name: string;
  /** The page with "Load unpacked", where the user installs the T3 Code extension. */
  readonly extensionsUrl: string;
  readonly dataDirectory: (host: HostPaths) => string | undefined;
  /** Where the browser looks for native messaging hosts: a folder, or a registry key on Windows. */
  readonly nativeMessaging: (
    host: HostPaths,
  ) => { readonly folder: string } | { readonly registryKey: string } | undefined;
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
    /** Under HKEY_CURRENT_USER. */
    readonly nativeMessaging: string;
  };
}): BrowserDefinition => {
  const dataDirectory = (host: HostPaths) => {
    if (host.platform === "darwin" && input.mac)
      return host.path.join(host.home, "Library", "Application Support", ...input.mac.data);
    if (host.platform === "linux" && input.linux)
      return host.path.join(linuxConfig(host), ...input.linux.data);
    if (host.platform === "win32" && input.windows)
      return host.path.join(windowsRoots(host).local, ...input.windows.data);
    return undefined;
  };
  return {
    id: input.id,
    name: input.name,
    extensionsUrl: `${input.scheme}://extensions`,
    dataDirectory,
    nativeMessaging: (host) => {
      if (host.platform === "win32") {
        return input.windows ? { registryKey: input.windows.nativeMessaging } : undefined;
      }
      const data = dataDirectory(host);
      return data === undefined
        ? undefined
        : { folder: host.path.join(data, "NativeMessagingHosts") };
    },
    opener: (host) => {
      if (host.platform === "darwin" && input.mac)
        return { macApp: input.mac.app, executables: [] };
      if (host.platform === "linux" && input.linux) return { executables: input.linux.executables };
      if (host.platform === "win32" && input.windows) {
        const segments = input.windows.executable;
        return {
          executables: windowsRoots(host).programs.map((root) => host.path.join(root, ...segments)),
        };
      }
      return { executables: [] };
    },
  };
};

/** In the order Browser Use prefers when several have the extension connected. */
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
      nativeMessaging: "Software\\Google\\Chrome\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\Microsoft\\Edge\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\BraveSoftware\\Brave-Browser\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\Chromium\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\Vivaldi\\NativeMessagingHosts",
    },
  }),
  browser({
    id: "helium",
    name: "Helium",
    scheme: "chrome",
    mac: { data: ["net.imput.helium"], app: "Helium" },
  }),
  browser({
    id: "ardia",
    name: "Ardia",
    scheme: "ardia",
    // Chrome's data folder sits inside Ardia's. On Linux Ardia copies Chromium's native messaging
    // hosts into its own, so the Chromium entry already reaches it there.
    mac: { data: ["com.ardia.browser", "Chromium"], app: "Ardia" },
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
      nativeMessaging: "Software\\Google\\Chrome\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\Google\\Chrome\\NativeMessagingHosts",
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
      nativeMessaging: "Software\\Google\\Chrome\\NativeMessagingHosts",
    },
  }),
];

/** `SingletonLock` links to `<host>-<pid>` while the browser runs (macOS and Linux). */
export const singletonLockPid = (target: string): number | undefined => {
  const pid = Number(/-(\d+)$/.exec(target)?.[1]);
  return Number.isInteger(pid) && pid > 0 ? pid : undefined;
};
