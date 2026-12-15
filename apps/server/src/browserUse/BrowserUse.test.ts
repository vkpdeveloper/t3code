// oxlint-disable effecttsgo/node-builtin-import -- a raw server answers the browser socket upgrade with the 403 Chrome sends on Cancel.
import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import { ThreadId } from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as NodeHttp from "node:http";

import * as ServerConfig from "../config.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as BrowserUse from "./BrowserUse.ts";

const thread = ThreadId.make("thread-browser-use");

/**
 * A browser endpoint in the approval mode `chrome://inspect` starts: `/json` is a 404 and the
 * socket upgrade is refused with a 403, as when the user clicks Cancel.
 */
const declinedEndpoint = Effect.acquireRelease(
  Effect.callback<NodeHttp.Server>((resume) => {
    const server = NodeHttp.createServer((_request, response) => {
      response.statusCode = 404;
      response.end();
    });
    server.on("upgrade", (_request, socket) => {
      socket.end("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
    });
    server.listen(0, "127.0.0.1", () => resume(Effect.succeed(server)));
  }),
  (server) => Effect.callback<void>((resume) => void server.close(() => resume(Effect.void))),
).pipe(Effect.map((server) => (server.address() as { readonly port: number }).port));

/** Chromium's user data folder under a fake XDG config home, running as this process. */
const installChromium = Effect.fn(function* (options: {
  readonly running: boolean;
  readonly port?: number;
}) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const config = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-" });
  const data = path.join(config, "chromium");
  yield* fileSystem.makeDirectory(data, { recursive: true });
  if (options.running) {
    yield* fileSystem.symlink(`host-${process.pid}`, path.join(data, "SingletonLock"));
  }
  if (options.port !== undefined) {
    yield* fileSystem.writeFileString(
      path.join(data, "DevToolsActivePort"),
      `${options.port}\n/devtools/browser/0b2c1e1f-5a4e-4b8f-9d0a-7c3a1b2c3d4e`,
    );
  }
  return config;
});

const withBrowserUse = <A, E>(
  config: string,
  use: (browserUse: BrowserUse.BrowserUse["Service"]) => Effect.Effect<A, E>,
) =>
  Effect.gen(function* () {
    return yield* use(yield* BrowserUse.BrowserUse);
  }).pipe(
    Effect.provide(
      BrowserUse.layer.pipe(
        Layer.provide(ServerSettings.layerTest({ enableBrowserUse: true })),
        Layer.provide(ServerConfig.layerTest(config, { prefix: "t3-browser-use-state-" })),
        Layer.provide(NodeServices.layer),
      ),
    ),
    Effect.provideService(HostProcess.Platform, "linux"),
    Effect.provideService(HostProcess.HomeDirectory, config),
    Effect.provideService(HostProcess.Environment, { XDG_CONFIG_HOME: config }),
  );

describe("BrowserUse", () => {
  it.live("names what the user must do before agents can use their browser", () =>
    Effect.gen(function* () {
      const port = yield* declinedEndpoint;
      const declined = yield* installChromium({ running: true, port });
      const status = yield* withBrowserUse(declined, (browserUse) => browserUse.status);
      expect(status).toEqual({
        browsers: [
          {
            id: "chromium",
            name: "Chromium",
            running: true,
            debugging: true,
            debuggingUrl: "chrome://inspect/#remote-debugging",
          },
        ],
        active: "chromium",
        connection: "idle",
      });
      const [refused, after] = yield* withBrowserUse(declined, (browserUse) =>
        Effect.all([browserUse.tabs(thread).pipe(Effect.flip), browserUse.status]),
      );
      expect(refused.reason).toBe("declined");
      expect(after.connection).toBe("declined");

      // A port nothing listens on is left from an earlier session: remote debugging is off.
      const stale = yield* installChromium({ running: true, port: 9 });
      const off = yield* withBrowserUse(stale, (browserUse) =>
        browserUse.tabs(thread).pipe(Effect.flip),
      );
      expect(off.reason).toBe("debuggingOff");
      expect(off.detail).toContain("chrome://inspect/#remote-debugging");

      const closed = yield* installChromium({ running: false, port });
      const notRunning = yield* withBrowserUse(closed, (browserUse) =>
        browserUse.open(thread, { url: "example.com" }).pipe(Effect.flip),
      );
      expect(notRunning.reason).toBe("notRunning");

      const fileSystem = yield* FileSystem.FileSystem;
      const empty = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-browser-use-none-" });
      const none = yield* withBrowserUse(empty, (browserUse) =>
        browserUse.tabs(thread).pipe(Effect.flip),
      );
      expect(none.reason).toBe("noBrowser");
    }).pipe(Effect.scoped, Effect.provide(NodeServices.layer)),
  );
});
