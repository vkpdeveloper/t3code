import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import { ThreadId } from "@t3tools/contracts/baseSchemas";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as NodeNet from "node:net";

import * as ServerConfig from "../config.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as BrowserUse from "./BrowserUse.ts";
import { EXTENSION_ID, EXTENSION_VERSION, extensionSocketPath, NATIVE_HOST } from "./extension.ts";
import { decodeFrame, encodeFrame, FrameReader } from "./nativeHost.ts";

const thread = ThreadId.make("thread-browser-use");

/** Chromium's user data folder under a fake XDG config home, running as this process. */
const installChromium = Effect.fn(function* (options: { readonly running: boolean }) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const config = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-" });
  const data = path.join(config, "chromium");
  yield* fileSystem.makeDirectory(data, { recursive: true });
  if (options.running) {
    yield* fileSystem.symlink(`host-${process.pid}`, path.join(data, "SingletonLock"));
  }
  return config;
});

const withBrowserUse = <A, E>(
  config: string,
  use: (
    browserUse: BrowserUse.BrowserUse["Service"],
    stateDir: string,
  ) => Effect.Effect<A, E, FileSystem.FileSystem | Path.Path>,
) =>
  Effect.gen(function* () {
    const { stateDir } = yield* ServerConfig.ServerConfig;
    return yield* use(yield* BrowserUse.BrowserUse, stateDir);
  }).pipe(
    Effect.provide(
      BrowserUse.layer.pipe(
        Layer.provideMerge(ServerSettings.layerTest({ enableBrowserUse: true })),
        Layer.provideMerge(ServerConfig.layerTest(config, { prefix: "t3-browser-use-state-" })),
        Layer.provideMerge(NodeServices.layer),
      ),
    ),
    Effect.provideService(HostProcess.Platform, "linux"),
    Effect.provideService(HostProcess.HomeDirectory, config),
    Effect.provideService(HostProcess.Environment, { XDG_CONFIG_HOME: config }),
  );

/** The host Chrome starts for the extension, with an extension that answers as `version`. */
const connectHost = (socketPath: string, version: string) =>
  Effect.acquireRelease(
    Effect.callback<{
      readonly socket: NodeNet.Socket;
      readonly calls: Array<string>;
      readonly reloaded: Promise<void>;
    }>((resume) => {
      const calls: Array<string> = [];
      const reader = new FrameReader();
      let reload = () => undefined as void;
      const reloaded = new Promise<void>((resolve) => {
        reload = resolve;
      });
      const socket = NodeNet.connect(socketPath, () => {
        socket.write(encodeFrame({ browser: "chromium" }));
        resume(Effect.succeed({ socket, calls, reloaded }));
      });
      socket.on("data", (chunk: Buffer) => {
        for (const frame of reader.push(chunk)) {
          const { id, api } = decodeFrame(frame) as { readonly id: number; readonly api: string };
          calls.push(api);
          const result = api === "info" ? { version, userAgent: "Chrome/156.0.0.0" } : null;
          socket.write(encodeFrame({ id, result }));
          if (api === "runtime.reload") reload();
        }
      });
    }),
    ({ socket }) => Effect.sync(() => socket.destroy()),
  );

describe("BrowserUse", () => {
  it.live("installs the extension and names what the user must do next", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const running = yield* installChromium({ running: true });
      const [status, manifest, hostManifest, launcher] = yield* withBrowserUse(
        running,
        (browserUse) =>
          Effect.gen(function* () {
            const status = yield* browserUse.status;
            const host = yield* fileSystem.readFileString(
              path.join(running, "chromium", "NativeMessagingHosts", `${NATIVE_HOST}.json`),
            );
            return [
              status,
              yield* fileSystem.readFileString(path.join(status.extensionFolder, "manifest.json")),
              host,
              yield* fileSystem.readFileString(
                (JSON.parse(host) as { readonly path: string }).path,
              ),
            ] as const;
          }),
      );
      expect(status.browsers).toEqual([
        {
          id: "chromium",
          name: "Chromium",
          running: true,
          extension: false,
          extensionsUrl: "chrome://extensions",
        },
      ]);
      expect(status.active).toBe("chromium");
      expect(JSON.parse(manifest)).toMatchObject({ version: EXTENSION_VERSION });
      expect(JSON.parse(hostManifest)).toMatchObject({
        allowed_origins: [`chrome-extension://${EXTENSION_ID}/`],
      });
      // The launcher starts this T3 Code as the host, for this server's socket.
      expect(launcher).toContain("__browser-host");

      const closed = yield* installChromium({ running: false });
      const notRunning = yield* withBrowserUse(closed, (browserUse) =>
        browserUse.open(thread, { url: "example.com" }).pipe(Effect.flip),
      );
      expect(notRunning.reason).toBe("notRunning");

      const empty = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-none-" });
      const none = yield* withBrowserUse(empty, (browserUse) =>
        browserUse.tabs(thread).pipe(Effect.flip),
      );
      expect(none.reason).toBe("noBrowser");
    }).pipe(Effect.scoped, Effect.provide(NodeServices.layer)),
  );

  it.live("reloads an extension from an earlier T3 Code and works through a current one", () =>
    Effect.gen(function* () {
      const config = yield* installChromium({ running: true });
      yield* withBrowserUse(config, (browserUse, stateDir) =>
        Effect.gen(function* () {
          const socketPath = extensionSocketPath(stateDir, "linux");
          const older = yield* connectHost(socketPath, "0.1");
          yield* Effect.promise(() => older.reloaded);
          expect(older.calls).toEqual(["info", "runtime.reload"]);
          expect((yield* browserUse.status).browsers[0]?.extension).toBe(false);

          // This extension opens no tabs, so the agent's tab fails after Browser Use asks for it.
          const current = yield* connectHost(socketPath, EXTENSION_VERSION);
          yield* browserUse.open(thread, { url: "example.com" }).pipe(Effect.flip);
          expect(current.calls.slice(0, 2)).toEqual(["info", "tabs.create"]);
          expect((yield* browserUse.status).browsers[0]?.extension).toBe(true);
        }).pipe(Effect.scoped),
      );
    }).pipe(Effect.scoped, Effect.provide(NodeServices.layer)),
  );
});
