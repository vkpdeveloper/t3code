// oxlint-disable effecttsgo/node-builtin-import -- Runs the script sent over SSH in an isolated shell with fake commands.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

import * as NodeServices from "@effect/platform-node/NodeServices";
import { assert, describe, it } from "@effect/vitest";
import { MACHINE_AGENT_VERSION } from "@t3tools/contracts/machineAgent";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Sink from "effect/Sink";
import * as Stream from "effect/Stream";

import * as MachineAgentBinary from "./MachineAgentBinary.ts";
import * as MachineAgentInstaller from "./MachineAgentInstaller.ts";

/** Plays the remote host: runs what ssh would run there, in `home`, with fake `uname` and stdin. */
function fakeSshSpawner(home: string) {
  return ChildProcessSpawner.make((command) =>
    Effect.gen(function* () {
      assert.strictEqual(command._tag, "StandardCommand");
      if (command._tag !== "StandardCommand") return yield* Effect.die("unexpected command");
      const remote = command.args.slice(command.args.indexOf("--") + 2);
      const stdin = command.options.stdin;
      const input =
        typeof stdin === "object" && "stream" in stdin && Stream.isStream(stdin.stream)
          ? yield* stdin.stream.pipe(
              Stream.runFold(
                () => new Uint8Array(0),
                (all, chunk: Uint8Array) => {
                  const next = new Uint8Array(all.length + chunk.length);
                  next.set(all);
                  next.set(chunk, all.length);
                  return next;
                },
              ),
            )
          : new Uint8Array(0);
      // ssh joins the remote words with spaces for the remote login shell.
      const result = NodeChildProcess.spawnSync("/bin/sh", ["-c", remote.join(" ")], {
        input,
        env: { HOME: home, PATH: `${NodePath.join(home, "bin")}:/usr/bin:/bin` },
      });
      const code = ChildProcessSpawner.ExitCode(result.status ?? 1);
      return ChildProcessSpawner.makeHandle({
        pid: ChildProcessSpawner.ProcessId(123),
        stdout: Stream.make(new Uint8Array(result.stdout)),
        stderr: Stream.make(new Uint8Array(result.stderr)),
        all: Stream.empty,
        exitCode: Effect.succeed(code),
        exitStatus: Effect.succeed({ _tag: "Exited", code }),
        isRunning: Effect.succeed(false),
        kill: () => Effect.void,
        stdin: Sink.drain,
        getInputFd: () => Sink.drain,
        getOutputFd: () => Stream.empty,
        unref: Effect.succeed(Effect.void),
      });
    }),
  );
}

describe("MachineAgentInstaller over SSH", () => {
  it.effect("uploads the agent for the host's platform and upgrades an older one", () =>
    Effect.gen(function* () {
      const home = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "t3ma-install-"));
      yield* Effect.addFinalizer(() =>
        Effect.sync(() => NodeFS.rmSync(home, { recursive: true, force: true })),
      );
      NodeFS.mkdirSync(NodePath.join(home, "bin"));
      NodeFS.writeFileSync(NodePath.join(home, "bin/uname"), "#!/bin/sh\necho Linux x86_64\n", {
        mode: 0o755,
      });
      // The "binary": records its arguments and answers like the real agent.
      const fakeAgent = NodePath.join(home, "agent-build");
      const agentScript = (version: string) =>
        NodeFS.writeFileSync(
          fakeAgent,
          [
            "#!/bin/sh",
            'echo "$@" >> "$HOME/calls"',
            `[ "$1" = version ] && echo ${version} && exit 0`,
            `echo '{"service":"systemd","linger":true}'`,
          ].join("\n"),
          { mode: 0o755 },
        );
      const resolved: Array<string> = [];
      const binary = MachineAgentBinary.MachineAgentBinary.of({
        localTarget: null,
        resolve: (target) =>
          Effect.sync(() => {
            resolved.push(target);
            return { path: fakeAgent, fromSource: false };
          }),
      });
      const installer = yield* MachineAgentInstaller.MachineAgentInstaller.pipe(
        Effect.provide(
          MachineAgentInstaller.layer.pipe(
            Layer.provide(Layer.succeed(MachineAgentBinary.MachineAgentBinary, binary)),
            Layer.provide(
              Layer.succeed(ChildProcessSpawner.ChildProcessSpawner, fakeSshSpawner(home)),
            ),
            Layer.provide(NodeServices.layer),
          ),
        ),
      );
      const location = {
        kind: "ssh" as const,
        target: MachineAgentInstaller.sshTargetFromString("vaibhav@dell"),
      };
      const installed = NodePath.join(home, ".local/share/t3-machine-agent");

      agentScript("0.0.1");
      assert.deepStrictEqual(yield* installer.install(location), {
        service: "systemd",
        linger: true,
      });
      assert.deepStrictEqual(resolved, ["x86_64-unknown-linux-musl"]);
      assert.strictEqual(
        NodeFS.readlinkSync(NodePath.join(installed, "current")),
        MACHINE_AGENT_VERSION,
      );
      assert.strictEqual(
        NodeFS.readFileSync(
          NodePath.join(installed, MACHINE_AGENT_VERSION, "t3-machine-agent"),
          "utf8",
        ),
        NodeFS.readFileSync(fakeAgent, "utf8"),
      );

      // The installed agent reports 0.0.1, older than the bundled one, so ensure reinstalls.
      agentScript(MACHINE_AGENT_VERSION);
      assert.isNotNull(yield* installer.ensure(location));
      // Now it reports the bundled version, so nothing is uploaded.
      assert.isNull(yield* installer.ensure(location));
      assert.deepStrictEqual(
        NodeFS.readFileSync(NodePath.join(home, "calls"), "utf8").split("\n"),
        ["install", "version", "install", "version", ""],
      );
    }).pipe(Effect.scoped),
  );
});
