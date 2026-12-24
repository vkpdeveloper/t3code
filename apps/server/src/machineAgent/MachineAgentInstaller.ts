import type { DesktopSshEnvironmentTarget } from "@t3tools/contracts/ipc";
import {
  MACHINE_AGENT_VERSION,
  MachineAgentError,
  MachineAgentInstallReport,
} from "@t3tools/contracts/machineAgent";
import * as ChildProcess from "effect/process/ChildProcess";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import {
  baseSshArgs,
  buildSshHostSpecEffect,
  getLastNonEmptyOutputLine,
  resolveSshCommand,
  runSshCommand,
  shellSingleQuote,
} from "@t3tools/ssh/command";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Stream from "effect/Stream";

import * as MachineAgentBinary from "./MachineAgentBinary.ts";

/** Where the agent runs: this machine, or an SSH host. */
export type MachineLocation =
  // `binaryPath` runs a source checkout's build directly instead of installing it.
  | { readonly kind: "local"; readonly binaryPath?: string }
  | { readonly kind: "ssh"; readonly target: DesktopSshEnvironmentTarget };

const AGENT_DIR = '"$HOME/.local/share/t3-machine-agent"';
const CURRENT_AGENT = `${AGENT_DIR}/current/t3-machine-agent`;
const INSTALL_TIMEOUT_MS = 120_000;

/** `user@host` or an ssh config alias, resolved by ssh itself. */
export function sshTargetFromString(target: string): DesktopSshEnvironmentTarget {
  const at = target.lastIndexOf("@");
  const host = at === -1 ? target : target.slice(at + 1);
  return {
    alias: host,
    hostname: host,
    username: at === -1 ? null : target.slice(0, at),
    port: null,
  };
}

/** Whether `version` is older than `than`, comparing dotted numbers. */
export function isOlderAgentVersion(version: string, than: string): boolean {
  const parts = (value: string) => value.split(".").map((part) => Number.parseInt(part, 10) || 0);
  const [left, right] = [parts(version), parts(than)];
  for (let index = 0; index < Math.max(left.length, right.length); index++) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) return difference < 0;
  }
  return false;
}

// Over SSH the remote login shell may be fish or zsh, so every script runs under `sh -c`.
function uploadScript(version: string): string {
  return [
    "set -e",
    `d=${AGENT_DIR}/${version}`,
    'mkdir -p "$d"',
    'cat > "$d/t3-machine-agent.tmp"',
    'chmod 755 "$d/t3-machine-agent.tmp"',
    'mv -f "$d/t3-machine-agent.tmp" "$d/t3-machine-agent"',
    `ln -sfn ${version} ${AGENT_DIR}/current`,
    `exec ${CURRENT_AGENT} install`,
  ].join("\n");
}

const decodeInstallReport = Schema.decodeUnknownEffect(
  Schema.fromJsonString(MachineAgentInstallReport),
);

export class MachineAgentInstaller extends Context.Service<
  MachineAgentInstaller,
  {
    /** Installs or upgrades the agent unless the bundled version already runs there. */
    readonly ensure: (
      location: MachineLocation,
    ) => Effect.Effect<MachineAgentInstallReport | null, MachineAgentError>;
    readonly install: (
      location: MachineLocation,
    ) => Effect.Effect<MachineAgentInstallReport, MachineAgentError>;
    readonly uninstall: (location: MachineLocation) => Effect.Effect<void, MachineAgentError>;
    /** The command that streams the agent's NDJSON, for a long-lived child process. */
    readonly attachCommand: (
      location: MachineLocation,
    ) => Effect.Effect<ChildProcess.Command, MachineAgentError>;
  }
>()("t3/machineAgent/MachineAgentInstaller") {}

const make = Effect.gen(function* () {
  const binary = yield* MachineAgentBinary.MachineAgentBinary;
  const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;

  const runLocal = Effect.fn("MachineAgentInstaller.runLocal")(function* (
    script: string,
    stdin?: Uint8Array,
  ) {
    return yield* Effect.scoped(
      Effect.gen(function* () {
        const child = yield* spawner.spawn(
          ChildProcess.make("sh", ["-c", script], {
            stdin: { stream: stdin === undefined ? Stream.empty : Stream.make(stdin) },
            stderr: "pipe",
          }),
        );
        const [stdout, stderr, exitCode] = yield* Effect.all(
          [
            child.stdout.pipe(Stream.decodeText(), Stream.mkString),
            child.stderr.pipe(Stream.decodeText(), Stream.mkString),
            child.exitCode,
          ],
          { concurrency: "unbounded" },
        );
        if (Number(exitCode) !== 0) {
          return yield* new MachineAgentError({
            message: stderr.trim() || `Command failed with exit code ${exitCode}.`,
          });
        }
        return stdout;
      }),
    ).pipe(
      Effect.timeout(INSTALL_TIMEOUT_MS),
      Effect.catchTags({
        PlatformError: (cause) => Effect.fail(new MachineAgentError({ message: cause.message })),
        TimeoutError: () => Effect.fail(new MachineAgentError({ message: "Timed out." })),
      }),
    );
  });

  const run = (location: MachineLocation, script: string, stdin?: Uint8Array) =>
    location.kind === "local"
      ? runLocal(script, stdin)
      : runSshCommand(location.target, {
          remoteCommandArgs: ["sh", "-c", shellSingleQuote(script)],
          ...(stdin === undefined ? {} : { stdin }),
          timeoutMs: INSTALL_TIMEOUT_MS,
        }).pipe(
          Effect.map((result) => result.stdout),
          Effect.catchTags({
            SshCommandError: (cause) =>
              Effect.fail(new MachineAgentError({ message: cause.message })),
            SshInvalidTargetError: (cause) =>
              Effect.fail(new MachineAgentError({ message: cause.message })),
          }),
          Effect.provideService(ChildProcessSpawner.ChildProcessSpawner, spawner),
          Effect.provideService(FileSystem.FileSystem, fileSystem),
          Effect.provideService(Path.Path, path),
        );

  const install = Effect.fn("MachineAgentInstaller.install")(function* (location: MachineLocation) {
    const uname = yield* run(location, "uname -sm");
    const target = MachineAgentBinary.machineAgentTargetFromUname(uname);
    if (target === null) {
      return yield* new MachineAgentError({
        message: `The machine agent does not run on ${uname.trim() || "this system"}. It supports Linux and macOS on x86_64 and arm64.`,
      });
    }
    const resolved = yield* binary
      .resolve(target)
      .pipe(Effect.mapError((cause) => new MachineAgentError({ message: cause.message })));
    const bytes = yield* fileSystem
      .readFile(resolved.path)
      .pipe(Effect.mapError((cause) => new MachineAgentError({ message: cause.message })));
    const output = yield* run(location, uploadScript(MACHINE_AGENT_VERSION), bytes);
    return yield* decodeInstallReport(getLastNonEmptyOutputLine(output) ?? "").pipe(
      Effect.tapError((cause) =>
        Effect.logDebug("Could not read the machine agent's install report.", { cause }),
      ),
      Effect.mapError(
        () => new MachineAgentError({ message: "The machine agent did not report its install." }),
      ),
    );
  });

  const ensure = Effect.fn("MachineAgentInstaller.ensure")(function* (location: MachineLocation) {
    const installed = (yield* run(location, `${CURRENT_AGENT} version 2>/dev/null || true`)).trim();
    if (installed !== "" && !isOlderAgentVersion(installed, MACHINE_AGENT_VERSION)) return null;
    return yield* install(location);
  });

  const uninstall = Effect.fn("MachineAgentInstaller.uninstall")(function* (
    location: MachineLocation,
  ) {
    yield* run(location, `[ -x ${CURRENT_AGENT} ] && ${CURRENT_AGENT} uninstall || true`);
  });

  const attachCommand = Effect.fn("MachineAgentInstaller.attachCommand")(function* (
    location: MachineLocation,
  ) {
    if (location.kind === "local") {
      const agent =
        location.binaryPath === undefined ? CURRENT_AGENT : shellSingleQuote(location.binaryPath);
      return ChildProcess.make("sh", ["-c", `exec ${agent} attach`], {
        stdin: { stream: "pipe", endOnDone: false },
        stdout: "pipe",
        stderr: "pipe",
        forceKillAfter: "2 seconds",
      });
    }
    const hostSpec = yield* buildSshHostSpecEffect(location.target).pipe(
      Effect.mapError((cause) => new MachineAgentError({ message: cause.message })),
    );
    const sshCommand = yield* resolveSshCommand;
    return ChildProcess.make(
      sshCommand,
      [
        ...baseSshArgs(location.target, { batchMode: "yes" }),
        // A dead link must end the stream so the card goes offline and reconnects.
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=3",
        "--",
        hostSpec,
        "sh",
        "-c",
        shellSingleQuote(`exec ${CURRENT_AGENT} attach`),
      ],
      {
        stdin: { stream: "pipe", endOnDone: false },
        stdout: "pipe",
        stderr: "pipe",
        forceKillAfter: "2 seconds",
      },
    );
  });

  return MachineAgentInstaller.of({ ensure, install, uninstall, attachCommand });
});

export const layer = Layer.effect(MachineAgentInstaller, make);
