// oxlint-disable effecttsgo/node-builtin-import, effecttsgo/global-timers -- the worker process is an external runtime boundary.
import * as NodeChildProcess from "node:child_process";
import * as NodeReadline from "node:readline";
import * as NodeURL from "node:url";

import {
  ComputerUseActResult,
  ComputerUseAppsResult,
  ComputerUseError,
  type ComputerUseErrorReason,
  ComputerUseSnapshotResult,
  ComputerUseStatus,
  type ComputerUsePermission,
  type ComputerUseActInput,
  type ComputerUseAppsInput,
  type ComputerUseSnapshotInput,
} from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Schema from "effect/Schema";

import type { ComputerUseWorkerReply, ComputerUseWorkerRequest } from "./computerUseWorker.ts";
import { readResponsibleApp } from "./responsibleApp.ts";

/** A native call that has not answered by then is stuck; the worker is replaced. */
const REQUEST_DEADLINE_MS = 30_000;
const IDLE_SHUTDOWN_MS = 2 * 60_000;
// Larger images cost the model more and gain little; coordinates map back through the worker.
const MAX_IMAGE_SIDE = 1_440;

type WorkerParams = Omit<ComputerUseWorkerRequest, "id">;

interface RunningWorker {
  readonly process: NodeChildProcess.ChildProcess;
  readonly waiting: Map<number, (reply: ComputerUseWorkerReply) => void>;
  stderr: string;
}

export class ComputerUse extends Context.Service<
  ComputerUse,
  {
    readonly apps: (
      input: ComputerUseAppsInput,
    ) => Effect.Effect<ComputerUseAppsResult, ComputerUseError>;
    /** Refs from a thread's snapshot serve only that thread's acts. */
    readonly snapshot: (
      input: ComputerUseSnapshotInput,
      threadId: string,
    ) => Effect.Effect<ComputerUseSnapshotResult, ComputerUseError>;
    readonly act: (
      input: ComputerUseActInput,
      threadId: string,
    ) => Effect.Effect<ComputerUseActResult, ComputerUseError>;
    /** The Mac permissions Computer Use needs, as this server's process holds them now. */
    readonly status: Effect.Effect<ComputerUseStatus>;
    /** Opens the System Settings pane for a permission on the Mac that runs T3 Code. */
    readonly openSettings: (permission: ComputerUsePermission) => Effect.Effect<void>;
  }
>()("t3/computer/ComputerUse") {}

const PERMISSION_SETTINGS_URLS: Record<ComputerUsePermission, string> = {
  accessibility: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
  "screen-recording":
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
};

const UNSUPPORTED: ComputerUseStatus = {
  supported: false,
  accessibility: null,
  screenRecording: null,
  responsibleApp: null,
};

const failure = (reason: ComputerUseErrorReason, detail: string) =>
  new ComputerUseError({ reason, detail });

const makeWorkerClient = (host: {
  readonly executable: string;
  readonly isExecutable: boolean;
  readonly environment: NodeJS.ProcessEnv;
}) => {
  // In a bundle import.meta.url is bin.mjs's chunk; development and tests use this source module.
  const entry = NodeURL.fileURLToPath(
    new URL(import.meta.url.endsWith(".ts") ? "../bin.ts" : "./bin.mjs", import.meta.url),
  );
  let worker: RunningWorker | undefined;
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  let nextId = 0;

  const stop = (running: RunningWorker) => {
    if (worker === running) worker = undefined;
    running.process.kill();
  };

  const start = (): RunningWorker => {
    const child = NodeChildProcess.spawn(
      host.executable,
      [...(host.isExecutable ? [] : [entry]), "__computer-use"],
      {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
        env: { ...host.environment, ELECTRON_RUN_AS_NODE: "1" },
      },
    );
    const running: RunningWorker = { process: child, waiting: new Map(), stderr: "" };
    const ended = (why: string) => {
      if (worker === running) worker = undefined;
      const detail = `The Computer Use process ended (${why}).${running.stderr.trim() ? ` ${running.stderr.trim().slice(-400)}` : ""}`;
      for (const [id, settle] of running.waiting)
        settle({ id, ok: false, reason: "unavailable", detail });
      running.waiting.clear();
    };
    child.on("error", (cause) => ended(cause.message));
    child.on("exit", (code, signal) => ended(signal ?? `exit ${code}`));
    child.stdin?.on("error", () => {});
    child.stderr?.setEncoding("utf8");
    child.stderr?.on("data", (chunk: string) => {
      running.stderr = (running.stderr + chunk).slice(-2_000);
    });
    if (child.stdout !== null) {
      NodeReadline.createInterface({ input: child.stdout }).on("line", (line) => {
        let reply: ComputerUseWorkerReply;
        try {
          reply = JSON.parse(line) as ComputerUseWorkerReply;
        } catch {
          return;
        }
        const settle = running.waiting.get(reply.id);
        running.waiting.delete(reply.id);
        settle?.(reply);
        if (worker === running && running.waiting.size === 0) {
          clearTimeout(idleTimer);
          idleTimer = setTimeout(() => {
            if (worker === running && running.waiting.size === 0) stop(running);
          }, IDLE_SHUTDOWN_MS);
          idleTimer.unref();
        }
      });
    }
    return running;
  };

  const request = (params: WorkerParams): Promise<ComputerUseWorkerReply> =>
    new Promise((resolve) => {
      clearTimeout(idleTimer);
      const running = (worker ??= start());
      const id = nextId++;
      const deadline = setTimeout(() => {
        running.waiting.delete(id);
        resolve({
          id,
          ok: false,
          reason: "timeout",
          detail:
            "The app did not answer accessibility within 30 seconds. It may be busy or hung; try again, or use the screenshot with x and y.",
        });
        // The worker may be stuck inside a native call; later requests get a fresh one.
        stop(running);
      }, REQUEST_DEADLINE_MS);
      running.waiting.set(id, (reply) => {
        clearTimeout(deadline);
        resolve(reply);
      });
      running.process.stdin?.write(`${JSON.stringify({ ...params, id })}\n`);
    });

  const close = () => {
    clearTimeout(idleTimer);
    if (worker) stop(worker);
  };

  return { request, close };
};

const make = Effect.gen(function* () {
  const host = {
    executable: yield* HostProcess.ExecutablePath,
    isExecutable: yield* HostProcess.IsExecutable,
    environment: yield* HostProcess.Environment,
  };
  const platform = yield* HostProcess.Platform;
  const client = makeWorkerClient(host);
  yield* Effect.addFinalizer(() => Effect.sync(client.close));
  let lastStatus: ComputerUseStatus | undefined;
  // macOS grants these to the app that started this server, which stays the same while it runs.
  let responsibleApp: ReturnType<typeof readResponsibleApp> | undefined;

  const call = <A>(
    params: WorkerParams,
    decode: (result: unknown) => Effect.Effect<A, Schema.SchemaError>,
  ) =>
    Effect.promise(() => client.request(params)).pipe(
      Effect.flatMap((reply) =>
        reply.ok
          ? decode(reply.result).pipe(
              Effect.mapError(() =>
                failure(
                  "actionFailed",
                  "The Computer Use process sent an answer T3 Code cannot read.",
                ),
              ),
            )
          : Effect.fail(failure(reply.reason, reply.detail)),
      ),
    );

  // macOS can keep a process's old answer after a grant, so each read asks a new process,
  // and a change restarts the worker that acts so it gets the new grant too.
  const status = Effect.promise(async (): Promise<ComputerUseStatus> => {
    if (platform !== "darwin") return UNSUPPORTED;
    const probe = makeWorkerClient(host);
    responsibleApp ??= readResponsibleApp(process.pid, host.executable);
    const [reply, app] = await Promise.all([
      probe.request({ method: "permissions", params: {} }).finally(probe.close),
      responsibleApp,
    ]);
    const permissions = reply.ok
      ? (reply.result as Pick<ComputerUseStatus, "accessibility" | "screenRecording">)
      : { accessibility: null, screenRecording: null };
    const next = { supported: true, ...permissions, responsibleApp: app };
    if (
      lastStatus !== undefined &&
      (lastStatus.accessibility !== next.accessibility ||
        lastStatus.screenRecording !== next.screenRecording)
    )
      client.close();
    lastStatus = next;
    return next;
  }).pipe(Effect.withSpan("ComputerUse.status"));

  const openSettings = Effect.fn("ComputerUse.openSettings")(function* (
    permission: ComputerUsePermission,
  ) {
    if (platform !== "darwin") return;
    // macOS lists an app only after it asks, and a server started from Terminal never has.
    const probe = makeWorkerClient(host);
    yield* Effect.promise(() =>
      probe.request({ method: "permissions", params: { ask: permission } }).finally(probe.close),
    ).pipe(Effect.timeout("3 seconds"), Effect.ignore);
    yield* Effect.callback<void>((resume) => {
      NodeChildProcess.execFile("open", [PERMISSION_SETTINGS_URLS[permission]], () =>
        resume(Effect.void),
      );
    });
  });

  return ComputerUse.of({
    status,
    openSettings,
    apps: Effect.fn("ComputerUse.apps")(function* (input) {
      return yield* call(
        { method: "apps", params: input },
        Schema.decodeUnknownEffect(ComputerUseAppsResult),
      );
    }),
    snapshot: Effect.fn("ComputerUse.snapshot")(function* (input, threadId) {
      return yield* call(
        { method: "snapshot", params: { ...input, threadId, maxImageSide: MAX_IMAGE_SIDE } },
        Schema.decodeUnknownEffect(ComputerUseSnapshotResult),
      );
    }),
    act: Effect.fn("ComputerUse.act")(function* (input, threadId) {
      return yield* call(
        { method: "act", params: { ...input, threadId } },
        Schema.decodeUnknownEffect(ComputerUseActResult),
      );
    }),
  });
});

export const layer = Layer.effect(ComputerUse, make);
