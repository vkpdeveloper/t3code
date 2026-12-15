import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";

import * as ServerConfig from "../config.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as BrowserUse from "./BrowserUse.ts";

const CHROME_DATA = ["Library", "Application Support", "Google", "Chrome"];
const CHROME_EXECUTABLE = [
  "Applications",
  "Google Chrome.app",
  "Contents",
  "MacOS",
  "Google Chrome",
];

/** A fake macOS home with Chrome installed and two profiles, Work active most recently. */
const installChrome = Effect.fn(function* (home: string) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const executable = path.join(home, ...CHROME_EXECUTABLE);
  yield* fileSystem.makeDirectory(path.dirname(executable), { recursive: true });
  yield* fileSystem.writeFileString(executable, "");
  const data = path.join(home, ...CHROME_DATA);
  const write = (relative: string, contents: string) =>
    Effect.gen(function* () {
      const file = path.join(data, relative);
      yield* fileSystem.makeDirectory(path.dirname(file), { recursive: true });
      yield* fileSystem.writeFileString(file, contents);
    });
  yield* write(
    "Local State",
    JSON.stringify({
      profile: {
        last_used: "Default",
        info_cache: {
          Default: { name: "Personal", active_time: 100 },
          "Profile 1": { name: "Work", user_name: "me@work.example", active_time: 200 },
          "Profile 9": { name: "Deleted" },
        },
      },
    }),
  );
  yield* write("Last Version", "151.0.7000.12\n");
  yield* write("Default/Network/Cookies", "personal-cookies");
  for (const [file, contents] of [
    ["Network/Cookies", "work-cookies"],
    ["Local Storage/leveldb/000003.log", "work-storage"],
    ["Cache/Cache_Data/data_0", "cache"],
    ["Service Worker/CacheStorage/blob", "cache"],
    ["Service Worker/Database/registrations", "workers"],
    ["History", "history"],
    ["Login Data", "passwords"],
    ["Account Web Data", "cards"],
    ["Sessions/Session_1", "open tabs"],
  ] as const) {
    yield* write(path.join("Profile 1", file), contents);
  }
  return { data, executable };
});

const layer = (home: string, enableBrowserUse = true) =>
  BrowserUse.layer.pipe(
    Layer.provide(ServerSettings.layerTest({ enableBrowserUse })),
    // A fixed base dir: a scoped one would delete the copy when each `prepare` returns.
    Layer.provide(ServerConfig.layerTest(home, `${home}/t3`)),
    Layer.provide(NodeServices.layer),
  );

const onMac = <A, E, R>(home: string, effect: Effect.Effect<A, E, R>) =>
  effect.pipe(
    Effect.provideService(HostProcess.Platform, "darwin"),
    Effect.provideService(HostProcess.HomeDirectory, home),
    Effect.provideService(HostProcess.Environment, {}),
  );

describe("BrowserUse", () => {
  it.effect("copies the most recently active profile's sign-ins, not its caches or secrets", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const home = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-home-" });
      const chrome = yield* installChrome(home);

      const { profiles, launch } = yield* onMac(
        home,
        Effect.gen(function* () {
          const browserUse = yield* BrowserUse.BrowserUse;
          return { profiles: yield* browserUse.profiles, launch: yield* browserUse.prepare };
        }).pipe(Effect.provide(layer(home))),
      );

      expect(profiles.profiles.map((profile) => profile.name).toSorted()).toEqual([
        "Personal",
        "Work",
      ]);
      expect(profiles.active).toEqual({ browser: "chrome", profile: "Profile 1" });
      expect(launch.executable).toBe(chrome.executable);
      expect(launch.profileDirectory).toBe("Profile 1");
      expect(launch.version).toBe("151.0.7000.12");

      const copy = path.join(launch.userDataDirectory, "Profile 1");
      const copied = (relative: string) => fileSystem.exists(path.join(copy, relative));
      expect(yield* fileSystem.readFileString(path.join(copy, "Network/Cookies"))).toBe(
        "work-cookies",
      );
      expect(yield* copied("Local Storage/leveldb/000003.log")).toBe(true);
      expect(yield* copied("Service Worker/Database/registrations")).toBe(true);
      for (const skipped of [
        "Cache",
        "Service Worker/CacheStorage",
        "History",
        "Login Data",
        "Account Web Data",
        "Sessions",
      ]) {
        expect(yield* copied(skipped), skipped).toBe(false);
      }
      expect(yield* fileSystem.exists(path.join(launch.userDataDirectory, "Default"))).toBe(false);
    }).pipe(Effect.provide(NodeServices.layer)),
  );

  it.effect("keeps whichever side wrote a file last and drops stale database journals", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const home = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-home-" });
      const chrome = yield* installChrome(home);
      const prepare = onMac(
        home,
        BrowserUse.BrowserUse.pipe(
          Effect.flatMap((browserUse) => browserUse.prepare),
          Effect.provide(layer(home)),
        ),
      );
      const source = path.join(chrome.data, "Profile 1");
      // Seconds since the epoch, both later than the copy itself, the agent's edit first.
      const AGENT_EDIT = 4_102_444_800;
      const USER_EDIT = AGENT_EDIT + 86_400;
      const touch = (file: string, contents: string, time: number) =>
        Effect.gen(function* () {
          yield* fileSystem.writeFileString(file, contents);
          yield* fileSystem.utimes(file, time, time);
        });

      const first = yield* prepare;
      const copy = path.join(first.userDataDirectory, "Profile 1");
      // A sign-in the agent made in Browser Use, after the user's browser last wrote that file.
      yield* touch(
        path.join(copy, "Local Storage/leveldb/000003.log"),
        "agent-sign-in",
        AGENT_EDIT,
      );
      // A sign-in the user made since, and a journal left from an earlier copy.
      yield* touch(path.join(source, "Network/Cookies"), "new-user-cookies", USER_EDIT);
      yield* fileSystem.writeFileString(path.join(copy, "Network/Cookies-journal"), "stale");

      yield* prepare;
      expect(yield* fileSystem.readFileString(path.join(copy, "Network/Cookies"))).toBe(
        "new-user-cookies",
      );
      expect(
        yield* fileSystem.readFileString(path.join(copy, "Local Storage/leveldb/000003.log")),
      ).toBe("agent-sign-in");
      expect(yield* fileSystem.exists(path.join(copy, "Network/Cookies-journal"))).toBe(false);
    }).pipe(Effect.provide(NodeServices.layer)),
  );

  it.effect("starts nothing while Browser Use is off", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const home = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-home-" });
      yield* installChrome(home);
      const error = yield* onMac(
        home,
        BrowserUse.BrowserUse.pipe(
          Effect.flatMap((browserUse) => browserUse.prepare),
          Effect.provide(layer(home, false)),
          Effect.flip,
        ),
      );
      expect(error.message).toContain("Browser Use is off");
      expect(yield* fileSystem.exists(`${home}/t3/userdata/browser-use`)).toBe(false);
    }).pipe(Effect.provide(NodeServices.layer)),
  );

  it.effect("says what to install when no browser profile exists", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const home = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-home-" });
      const error = yield* onMac(
        home,
        BrowserUse.BrowserUse.pipe(
          Effect.flatMap((browserUse) => browserUse.prepare),
          Effect.provide(layer(home)),
          Effect.flip,
        ),
      );
      expect(error.message).toContain("Browser Use needs Chrome, Edge, Brave");
    }).pipe(Effect.provide(NodeServices.layer)),
  );
});
