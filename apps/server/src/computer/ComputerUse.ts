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
    readonly snapshot: (
      input: ComputerUseSnapshotInput,
    ) => Effect.Effect<ComputerUseSnapshotResult, ComputerUseError>;
    readonly act: (
      input: ComputerUseActInput,
    ) => Effect.Effect<ComputerUseActResult, ComputerUseError>;
  }
>()("t3/computer/ComputerUse") {}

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
  const client = makeWorkerClient({
    executable: yield* HostProcess.ExecutablePath,
    isExecutable: yield* HostProcess.IsExecutable,
    environment: yield* HostProcess.Environment,
  });
  yield* Effect.addFinalizer(() => Effect.sync(client.close));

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

  return ComputerUse.of({
    apps: Effect.fn("ComputerUse.apps")(function* (input) {
      return yield* call(
        { method: "apps", params: input },
        Schema.decodeUnknownEffect(ComputerUseAppsResult),
      );
    }),
    snapshot: Effect.fn("ComputerUse.snapshot")(function* (input) {
      return yield* call(
        { method: "snapshot", params: { ...input, maxImageSide: MAX_IMAGE_SIDE } },
        Schema.decodeUnknownEffect(ComputerUseSnapshotResult),
      );
    }),
    act: Effect.fn("ComputerUse.act")(function* (input) {
      return yield* call(
        { method: "act", params: input },
        Schema.decodeUnknownEffect(ComputerUseActResult),
      );
    }),
  });
});

export const layer = Layer.effect(ComputerUse, make);
