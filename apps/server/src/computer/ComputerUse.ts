// oxlint-disable effecttsgo/node-builtin-import -- `permissions grant` outlives the request: it waits for the person in System Settings.
import * as NodeChildProcess from "node:child_process";

import type { ResolvedMcpServer } from "@t3tools/contracts/agentTools";
import {
  CUA_DRIVER_INSTALL_COMMAND,
  ComputerUseError,
  type ComputerUseErrorReason,
  type ComputerUseStatus,
} from "@t3tools/contracts/computerUse";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import type * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";

import * as ProcessRunner from "../processRunner.ts";

/**
 * On macOS `cua-driver mcp` proxies to this app, starting it through LaunchServices, so the
 * Accessibility and Screen Recording grants belong to Cua Driver, not to whatever started T3 Code.
 * It finds the app only at this path.
 */
const CUA_DRIVER = "/Applications/CuaDriver.app/Contents/MacOS/cua-driver";
/** Cua Driver's telemetry is on by default; the env turns it off for each process T3 starts. */
const TELEMETRY_OFF = { CUA_DRIVER_RS_TELEMETRY_ENABLED: "0" };

// Not `computer-use`: Claude Code reserves that name for its own computer use and reports a server
// given it as disabled.
export const COMPUTER_USE_MCP_SERVER: ResolvedMcpServer = {
  name: "cua-driver",
  transport: {
    type: "stdio",
    command: CUA_DRIVER,
    args: ["mcp"],
    env: Object.entries(TELEMETRY_OFF).map(([name, value]) => ({ name, value, sensitive: false })),
  },
  // The MCP gateway starts other command servers on first use, but only allows ones in settings.
  eager: true,
};

/** `cua-driver permissions status --json`; without the booleans when it had no answer. */
const decodePermissionStatus = Schema.decodeEffect(
  Schema.fromJsonString(
    Schema.Struct({
      accessibility: Schema.optional(Schema.Boolean),
      screen_recording: Schema.optional(Schema.Boolean),
    }),
  ),
);

/** `cua-driver test --json`, which stops at the first step that fails. */
const decodeTestReport = Schema.decodeEffect(
  Schema.fromJsonString(
    Schema.Struct({
      ok: Schema.Boolean,
      steps: Schema.Array(Schema.Struct({ status: Schema.String, message: Schema.String })),
    }),
  ),
);

export class ComputerUse extends Context.Service<
  ComputerUse,
  {
    /** Cua Driver on the Mac that runs T3 Code. Never prompts. */
    readonly status: Effect.Effect<ComputerUseStatus>;
    /** Runs Cua Driver's installer, then turns its telemetry off. */
    readonly install: Effect.Effect<void, ComputerUseError>;
    /** Opens Cua Driver's guide through its two System Settings switches. */
    readonly allow: Effect.Effect<void, ComputerUseError>;
    /** Cua Driver's own end-to-end check. */
    readonly check: Effect.Effect<void, ComputerUseError>;
    /** The MCP server agents get for Computer Use, once Cua Driver is installed. */
    readonly mcpServer: Effect.Effect<ResolvedMcpServer | undefined>;
  }
>()("t3/computer/ComputerUse") {}

const failure = (reason: ComputerUseErrorReason, detail: string) =>
  new ComputerUseError({ reason, detail });

const lastLine = (text: string) =>
  text
    .trim()
    .split("\n")
    .map((line) => line.trim())
    .findLast((line) => line.length > 0);

export const make = Effect.gen(function* () {
  const platform = yield* HostProcess.Platform;
  const fs = yield* FileSystem.FileSystem;
  const runner = yield* ProcessRunner.ProcessRunner;
  const environment = yield* HostProcess.Environment;
  let telemetryOff = false;

  const installed = fs.exists(CUA_DRIVER).pipe(Effect.orElseSucceed(() => false));

  const run = (args: ReadonlyArray<string>, timeout: Duration.Input) =>
    runner
      .run({ command: CUA_DRIVER, args, env: TELEMETRY_OFF, timeout })
      .pipe(
        Effect.mapError((cause) =>
          cause._tag === "ProcessTimeoutError"
            ? failure("timeout", "Cua Driver did not answer in time. Try again.")
            : failure("actionFailed", `Could not run Cua Driver: ${cause.message}`),
        ),
      );

  // The daemon starts through LaunchServices without T3's env, so only its saved setting reaches it.
  const turnOffTelemetry = run(["telemetry", "disable"], "5 seconds").pipe(
    Effect.tap((output) =>
      Effect.sync(() => {
        if (output.code === 0) telemetryOff = true;
      }),
    ),
    Effect.ignore,
  );

  const requireInstalled = Effect.gen(function* () {
    if (platform !== "darwin")
      return yield* failure("unsupported", "Computer Use runs only on a Mac.");
    if (!(yield* installed))
      return yield* failure("notInstalled", "Cua Driver is not installed. Install it first.");
  });

  const status = Effect.gen(function* () {
    if (platform !== "darwin")
      return { supported: false, installed: false, accessibility: null, screenRecording: null };
    if (!(yield* installed))
      return { supported: true, installed: false, accessibility: null, screenRecording: null };
    // Cua Driver answers as itself, starting its app briefly when it is not running.
    const answer = yield* run(["permissions", "status", "--json"], "20 seconds").pipe(
      Effect.flatMap((output) => decodePermissionStatus(output.stdout)),
      Effect.option,
      Effect.map(Option.getOrUndefined),
    );
    return {
      supported: true,
      installed: true,
      accessibility: answer?.accessibility ?? null,
      screenRecording: answer?.screen_recording ?? null,
    };
  }).pipe(Effect.withSpan("ComputerUse.status"));

  const install = Effect.gen(function* () {
    if (platform !== "darwin")
      return yield* failure("unsupported", "Computer Use runs only on a Mac.");
    const output = yield* runner
      .run({
        command: "/bin/bash",
        args: ["-c", CUA_DRIVER_INSTALL_COMMAND],
        env: { ...TELEMETRY_OFF, CUA_DRIVER_NO_CONNECT: "1", CUA_DRIVER_NO_TEST: "1" },
        timeout: "10 minutes",
        maxOutputBytes: 64_000,
        outputMode: "truncate",
      })
      .pipe(
        Effect.mapError((cause) =>
          cause._tag === "ProcessTimeoutError"
            ? failure("timeout", "The Cua Driver installer took over 10 minutes.")
            : failure("actionFailed", `Could not run the Cua Driver installer: ${cause.message}`),
        ),
      );
    if (output.code !== 0 || !(yield* installed))
      return yield* failure(
        "actionFailed",
        lastLine(output.stderr) ?? lastLine(output.stdout) ?? "The Cua Driver installer failed.",
      );
    yield* turnOffTelemetry;
  }).pipe(Effect.withSpan("ComputerUse.install"));

  const allow = Effect.gen(function* () {
    yield* requireInstalled;
    yield* turnOffTelemetry;
    // It runs until both switches are on, up to three minutes; setup's status shows the result.
    yield* Effect.callback<void, ComputerUseError>((resume) => {
      const child = NodeChildProcess.spawn(CUA_DRIVER, ["permissions", "grant"], {
        detached: true,
        stdio: "ignore",
        env: { ...environment, ...TELEMETRY_OFF },
      });
      child.once("error", (cause) =>
        resume(Effect.fail(failure("actionFailed", `Could not open Cua Driver: ${cause.message}`))),
      );
      child.once("spawn", () => {
        child.unref();
        resume(Effect.void);
      });
    });
  }).pipe(Effect.withSpan("ComputerUse.allow"));

  const check = Effect.gen(function* () {
    yield* requireInstalled;
    yield* turnOffTelemetry;
    const output = yield* run(["test", "--json"], "2 minutes");
    const report = yield* decodeTestReport(output.stdout).pipe(Effect.option);
    if (Option.isSome(report) && report.value.ok) return;
    const failed = Option.isSome(report)
      ? report.value.steps.find((step) => step.status === "fail")
      : undefined;
    return yield* failure(
      "actionFailed",
      failed === undefined
        ? (lastLine(output.stderr) ?? "Cua Driver's check failed.")
        : `${failed.message}.`,
    );
  }).pipe(Effect.withSpan("ComputerUse.check"));

  const mcpServer = Effect.gen(function* () {
    if (platform !== "darwin" || !(yield* installed)) return undefined;
    // Covers a Cua Driver installed before T3 Code set it up.
    if (!telemetryOff) yield* turnOffTelemetry;
    return COMPUTER_USE_MCP_SERVER;
  });

  return ComputerUse.of({ status, install, allow, check, mcpServer });
});

export const layer = Layer.effect(ComputerUse, make).pipe(Layer.provide(ProcessRunner.layer));
