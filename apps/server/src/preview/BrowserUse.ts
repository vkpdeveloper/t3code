import {
  type BrowserUseBrowserId,
  type BrowserUseProfileOption,
  type BrowserUseProfileSelection,
  type BrowserUseProfilesResult,
  sameBrowserUseProfile,
} from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";

import * as ServerConfig from "../config.ts";
import * as ServerSettings from "../serverSettings.ts";

/**
 * Browser Use runs the user's own installed browser, headless, on a copy of one of its profiles.
 * The copy keeps their sign-ins without ever opening a window, taking focus, or locking the
 * profile they are using. Launches resync it, so new sign-ins carry over.
 */

interface HostPaths {
  readonly platform: NodeJS.Platform;
  readonly home: string;
  readonly environment: NodeJS.ProcessEnv;
  readonly path: Path.Path;
}

interface BrowserDefinition {
  readonly id: BrowserUseBrowserId;
  readonly name: string;
  readonly dataDirectory: (host: HostPaths) => string | undefined;
  readonly executables: (host: HostPaths) => ReadonlyArray<string>;
}

const macBrowser = (
  host: HostPaths,
  dataSegments: ReadonlyArray<string>,
  app: string,
): { readonly data: string; readonly executables: ReadonlyArray<string> } => ({
  data: host.path.join(host.home, "Library", "Application Support", ...dataSegments),
  executables: ["/Applications", host.path.join(host.home, "Applications")].map((root) =>
    host.path.join(root, `${app}.app`, "Contents", "MacOS", app),
  ),
});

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
  dataDirectory: (host) => {
    if (host.platform === "darwin" && input.mac)
      return macBrowser(host, input.mac.data, input.mac.app).data;
    if (host.platform === "linux" && input.linux)
      return host.path.join(linuxConfig(host), ...input.linux.data);
    if (host.platform === "win32" && input.windows)
      return host.path.join(windowsRoots(host).local, ...input.windows.data);
    return undefined;
  },
  executables: (host) => {
    if (host.platform === "darwin" && input.mac)
      return macBrowser(host, input.mac.data, input.mac.app).executables;
    if (host.platform === "linux" && input.linux) return input.linux.executables;
    if (host.platform === "win32" && input.windows) {
      const segments = input.windows.executable;
      return windowsRoots(host).programs.map((root) => host.path.join(root, ...segments));
    }
    return [];
  },
});

// Listed in the order the default prefers when no profile has a last-active time.
const BROWSER_USE_BROWSERS: ReadonlyArray<BrowserDefinition> = [
  browser({
    id: "chrome",
    name: "Chrome",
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
    mac: { data: ["net.imput.helium"], app: "Helium" },
  }),
  browser({
    id: "chrome-beta",
    name: "Chrome Beta",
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
    mac: { data: ["Google", "Chrome Canary"], app: "Google Chrome Canary" },
    windows: {
      data: ["Google", "Chrome SxS", "User Data"],
      executable: ["Google", "Chrome SxS", "Application", "chrome.exe"],
    },
  }),
];

const LocalState = Schema.Struct({
  profile: Schema.optional(
    Schema.Struct({
      last_used: Schema.optional(Schema.String),
      info_cache: Schema.optional(
        Schema.Record(
          Schema.String,
          Schema.Struct({
            name: Schema.optional(Schema.String),
            user_name: Schema.optional(Schema.String),
            active_time: Schema.optional(Schema.Number),
          }),
        ),
      ),
    }),
  ),
});
const decodeLocalState = Schema.decodeUnknownEffect(Schema.fromJsonString(LocalState));

interface DiscoveredProfile extends BrowserUseProfileOption {
  readonly executable: string;
  readonly dataDirectory: string;
  readonly activeTime: number;
  readonly lastUsed: boolean;
}

// Caches, extensions, browsing history, saved passwords and card data stay behind: an agent
// needs the sign-ins, not the rest. Restoring the user's open tabs would load all of them.
const SKIPPED_PROFILE_ENTRIES = new Set(
  [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GraphiteDawnCache",
    "GrShaderCache",
    "ShaderCache",
    "blob_storage",
    "Download Service",
    "Extensions",
    "Extension Rules",
    "Extension Scripts",
    "Extension State",
    "Local Extension Settings",
    "Managed Extension Settings",
    "Sync Extension Settings",
    "Sessions",
    "Current Session",
    "Current Tabs",
    "Last Session",
    "Last Tabs",
    "History",
    "History-journal",
    "Favicons",
    "Favicons-journal",
    "Top Sites",
    "Top Sites-journal",
    "Visited Links",
    "Shortcuts",
    "Shortcuts-journal",
    "Network Action Predictor",
    "Network Action Predictor-journal",
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Login Data For Account-journal",
    "Web Data",
    "Web Data-journal",
    "Account Web Data",
    "Account Web Data-journal",
    "optimization_guide_hint_cache_store",
    "optimization_guide_model_and_features_store",
    "VideoDecodeStats",
  ].map((name) => name.toLowerCase()),
);
const SKIPPED_SERVICE_WORKER_ENTRIES = new Set(["cachestorage", "scriptcache"]);
// A copied database left with another copy's journal would replay stale pages into it.
const SQLITE_SIDECAR = /-(journal|wal|shm)$/;

const isSkippedProfileEntry = (segments: ReadonlyArray<string>) => {
  const [first, second] = segments.map((segment) => segment.toLowerCase());
  if (first === undefined) return false;
  if (SKIPPED_PROFILE_ENTRIES.has(first)) return true;
  return (
    first === "service worker" && second !== undefined && SKIPPED_SERVICE_WORKER_ENTRIES.has(second)
  );
};

export class BrowserUseUnavailableError extends Schema.TaggedError<BrowserUseUnavailableError>()(
  "BrowserUseUnavailableError",
  { detail: Schema.String },
) {
  override get message(): string {
    return this.detail;
  }
}

export interface BrowserUseLaunch {
  readonly executable: string;
  readonly userDataDirectory: string;
  readonly profileDirectory: string;
  /** The installed browser's version, from its `Last Version` file, to name it in the user agent. */
  readonly version: string | undefined;
  readonly label: string;
}

export class BrowserUse extends Context.Service<
  BrowserUse,
  {
    readonly profiles: Effect.Effect<BrowserUseProfilesResult>;
    /** The profile saved in settings; null means the one used last. */
    readonly savedProfile: Effect.Effect<BrowserUseProfileSelection | null>;
    /** Refreshes the copy of the chosen profile and says how to start the browser on it. */
    readonly prepare: Effect.Effect<BrowserUseLaunch, BrowserUseUnavailableError>;
  }
>()("t3/preview/BrowserUse") {}

const make = Effect.gen(function* () {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const config = yield* ServerConfig.ServerConfig;
  const settings = yield* ServerSettings.ServerSettingsService;
  const host: HostPaths = {
    platform: yield* HostProcess.Platform,
    home: yield* HostProcess.HomeDirectory,
    environment: yield* HostProcess.Environment,
    path,
  };
  const copiesRoot = path.join(config.stateDir, "browser-use");
  // Two launches syncing one copy at once would interleave their writes.
  const syncLock = yield* Semaphore.make(1);

  const exists = (target: string) =>
    fileSystem.exists(target).pipe(Effect.orElseSucceed(() => false));

  const discoverBrowser = Effect.fn("BrowserUse.discoverBrowser")(function* (
    definition: BrowserDefinition,
  ) {
    const dataDirectory = definition.dataDirectory(host);
    if (dataDirectory === undefined) return [];
    let executable: string | undefined;
    for (const candidate of definition.executables(host)) {
      if (yield* exists(candidate)) {
        executable = candidate;
        break;
      }
    }
    if (executable === undefined) return [];
    const localState = yield* fileSystem
      .readFileString(path.join(dataDirectory, "Local State"))
      .pipe(Effect.flatMap(decodeLocalState), Effect.option);
    if (localState._tag === "None") return [];
    const lastUsed = localState.value.profile?.last_used;
    const profiles: DiscoveredProfile[] = [];
    for (const [folder, info] of Object.entries(localState.value.profile?.info_cache ?? {})) {
      // A profile can stay listed after its folder is deleted.
      if (!(yield* exists(path.join(dataDirectory, folder)))) continue;
      profiles.push({
        browser: definition.id,
        browserName: definition.name,
        profile: folder,
        name: info.name?.trim() || folder,
        ...(info.user_name?.trim() ? { email: info.user_name.trim() } : {}),
        executable,
        dataDirectory,
        activeTime: info.active_time ?? 0,
        lastUsed: folder === lastUsed,
      });
    }
    return profiles;
  });

  const discover = Effect.forEach(BROWSER_USE_BROWSERS, discoverBrowser, {
    concurrency: "unbounded",
  }).pipe(
    Effect.map((found) => found.flat()),
    Effect.withSpan("BrowserUse.discover"),
  );

  const chooseProfile = (
    profiles: ReadonlyArray<DiscoveredProfile>,
    saved: BrowserUseProfileSelection | null,
  ): DiscoveredProfile | undefined => {
    const savedMatch = profiles.find((profile) => sameBrowserUseProfile(profile, saved));
    if (savedMatch) return savedMatch;
    // The profile the user had open most recently; Chrome records when each one was active.
    const byActivity = profiles.toSorted((left, right) => right.activeTime - left.activeTime)[0];
    if (byActivity && byActivity.activeTime > 0) return byActivity;
    return profiles.find((profile) => profile.lastUsed) ?? profiles[0];
  };

  const savedSelection = settings.getSettings.pipe(
    Effect.map((current) => current.browserUseProfile),
    Effect.orElseSucceed(() => null),
  );

  const profiles: BrowserUse["Service"]["profiles"] = Effect.gen(function* () {
    const found = yield* discover;
    const active = chooseProfile(found, yield* savedSelection);
    return {
      profiles: found.map(({ browser, browserName, profile, name, email }) => ({
        browser,
        browserName,
        profile,
        name,
        ...(email === undefined ? {} : { email }),
      })),
      active: active === undefined ? null : { browser: active.browser, profile: active.profile },
    };
  }).pipe(Effect.withSpan("BrowserUse.profiles"));

  /** Copies only files changed since the copy last wrote them, so a relaunch takes a moment. */
  const syncDirectory = Effect.fn("BrowserUse.syncDirectory")(function* (
    source: string,
    target: string,
  ) {
    yield* fileSystem.makeDirectory(target, { recursive: true });
    const entries = yield* fileSystem.readDirectory(source, { recursive: true });
    const copied = new Set<string>();
    for (const entry of entries) {
      if (isSkippedProfileEntry(entry.split(/[\\/]/))) continue;
      const from = path.join(source, entry);
      const to = path.join(target, entry);
      const info = yield* fileSystem.stat(from).pipe(Effect.option);
      if (info._tag === "None") continue;
      if (info.value.type === "Directory") {
        yield* fileSystem.makeDirectory(to, { recursive: true }).pipe(Effect.ignore);
        continue;
      }
      if (info.value.type !== "File") continue;
      copied.add(entry);
      const existing = yield* fileSystem.stat(to).pipe(Effect.option);
      const sourceTime = info.value.mtime._tag === "Some" ? info.value.mtime.value.getTime() : 0;
      const targetTime =
        existing._tag === "Some" && existing.value.mtime._tag === "Some"
          ? existing.value.mtime.value.getTime()
          : -1;
      // The later writer wins: a sign-in the user made since the last copy replaces the copy's
      // file, and one the agent made in Browser Use survives until the user changes that file.
      if (targetTime >= sourceTime) continue;
      yield* fileSystem.makeDirectory(path.dirname(to), { recursive: true }).pipe(Effect.ignore);
      // A file the browser holds open exclusively (Windows) keeps the copy it had.
      yield* fileSystem.copyFile(from, to).pipe(Effect.ignore);
    }
    const leftovers = yield* fileSystem
      .readDirectory(target, { recursive: true })
      .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
    for (const entry of leftovers) {
      if (SQLITE_SIDECAR.test(entry) && !copied.has(entry)) {
        yield* fileSystem.remove(path.join(target, entry)).pipe(Effect.ignore);
      }
    }
  });

  const prepare: BrowserUse["Service"]["prepare"] = Effect.gen(function* () {
    const enabled = yield* settings.getSettings.pipe(
      Effect.map((current) => current.enableBrowserUse),
      Effect.orElseSucceed(() => false),
    );
    if (!enabled) {
      return yield* new BrowserUseUnavailableError({
        detail:
          "Browser Use is off. Ask the user to turn it on in Settings > Browser > Browser Use, then try again.",
      });
    }
    const found = yield* discover;
    const chosen = chooseProfile(found, yield* savedSelection);
    if (chosen === undefined) {
      return yield* new BrowserUseUnavailableError({
        detail:
          "Browser Use needs Chrome, Edge, Brave, Chromium or Vivaldi with at least one profile on the machine that runs T3 Code. None was found. Use the T3 browser (preview tools without profileId) instead, or ask the user to install one.",
      });
    }
    const userDataDirectory = path.join(copiesRoot, chosen.browser);
    yield* Effect.gen(function* () {
      yield* fileSystem.makeDirectory(userDataDirectory, { recursive: true });
      for (const file of ["Local State", "Last Version"]) {
        const from = path.join(chosen.dataDirectory, file);
        if (yield* exists(from)) {
          yield* fileSystem.copyFile(from, path.join(userDataDirectory, file));
        }
      }
      yield* syncDirectory(
        path.join(chosen.dataDirectory, chosen.profile),
        path.join(userDataDirectory, chosen.profile),
      );
    }).pipe(
      syncLock.withPermits(1),
      Effect.mapError(
        (cause) =>
          new BrowserUseUnavailableError({
            detail: `T3 Code could not copy the ${chosen.browserName} profile "${chosen.name}" for Browser Use: ${cause.message}`,
          }),
      ),
    );
    const version = yield* fileSystem
      .readFileString(path.join(userDataDirectory, "Last Version"))
      .pipe(
        Effect.map((value) => value.trim() || undefined),
        Effect.orElseSucceed(() => undefined),
      );
    return {
      executable: chosen.executable,
      userDataDirectory,
      profileDirectory: chosen.profile,
      version,
      label: `${chosen.browserName} · ${chosen.name}`,
    };
  }).pipe(Effect.withSpan("BrowserUse.prepare"));

  return BrowserUse.of({ profiles, prepare, savedProfile: savedSelection });
});

export const layer = Layer.effect(BrowserUse, make);
