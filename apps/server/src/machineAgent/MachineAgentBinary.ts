import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";

const MACHINE_AGENT_TARGETS = [
  "x86_64-unknown-linux-musl",
  "aarch64-unknown-linux-musl",
  "aarch64-apple-darwin",
  "x86_64-apple-darwin",
] as const;
export type MachineAgentTarget = (typeof MACHINE_AGENT_TARGETS)[number];

const BINARY_NAME = "t3-machine-agent";

/** The agent build for a machine, from its `uname -sm`, such as `Linux x86_64`. */
export function machineAgentTargetFromUname(uname: string): MachineAgentTarget | null {
  const [system, machine] = uname.trim().split(/\s+/u);
  const arm = machine === "aarch64" || machine === "arm64";
  const x64 = machine === "x86_64" || machine === "amd64";
  if (system === "Linux") {
    return arm ? "aarch64-unknown-linux-musl" : x64 ? "x86_64-unknown-linux-musl" : null;
  }
  if (system === "Darwin") {
    return arm ? "aarch64-apple-darwin" : x64 ? "x86_64-apple-darwin" : null;
  }
  return null;
}

function localTarget(
  platform: NodeJS.Platform,
  architecture: NodeJS.Architecture,
): MachineAgentTarget | null {
  const system = platform === "linux" ? "Linux" : platform === "darwin" ? "Darwin" : null;
  // Node says `x64` where `uname -m` says `x86_64`.
  const machine = architecture === "x64" ? "x86_64" : architecture;
  return system === null ? null : machineAgentTargetFromUname(`${system} ${machine}`);
}

export class MachineAgentBinaryNotFound extends Schema.TaggedError<MachineAgentBinaryNotFound>()(
  "MachineAgentBinaryNotFound",
  { target: Schema.String },
) {
  override get message(): string {
    return `This T3 build has no machine agent for ${this.target}.`;
  }
}

export class MachineAgentBinary extends Context.Service<
  MachineAgentBinary,
  {
    /** This machine's target, or null where the agent does not run (Windows). */
    readonly localTarget: MachineAgentTarget | null;
    readonly resolve: (
      target: MachineAgentTarget,
    ) => Effect.Effect<
      { readonly path: string; readonly fromSource: boolean },
      MachineAgentBinaryNotFound
    >;
  }
>()("t3/machineAgent/MachineAgentBinary") {}

const make = Effect.gen(function* () {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const platform = yield* HostProcess.Platform;
  const architecture = yield* HostProcess.Architecture;
  const environment = yield* HostProcess.Environment;
  const ownTarget = localTarget(platform, architecture);

  const resolve = Effect.fn("MachineAgentBinary.resolve")(function* (target: MachineAgentTarget) {
    // Packaged builds ship every target next to the server bundle; a source checkout has
    // whatever `cargo build` produced. The desktop app keeps them beside its ASAR, where
    // they can run.
    const serverDir = import.meta.dirname.replace(/\.asar([\\/])/g, ".asar.unpacked$1");
    const bundled = [
      environment.T3CODE_MACHINE_AGENT_DIR,
      path.resolve(serverDir, "machine-agent"),
      path.resolve(serverDir, "../machine-agent"),
    ]
      .filter((directory): directory is string => Boolean(directory))
      .map((directory) => path.join(directory, target, BINARY_NAME));
    const crates = [
      path.resolve(import.meta.dirname, "../../../../native/machine-agent"),
      path.resolve(import.meta.dirname, "../../../native/machine-agent"),
    ];
    const fromSource = crates.flatMap((crate) => [
      path.join(crate, "target", target, "release", BINARY_NAME),
      ...(target === ownTarget
        ? [
            path.join(crate, "target", "release", BINARY_NAME),
            path.join(crate, "target", "debug", BINARY_NAME),
          ]
        : []),
    ]);
    for (const [candidates, isSource] of [
      [bundled, false],
      [fromSource, true],
    ] as const) {
      for (const candidate of candidates) {
        const stat = yield* fileSystem.stat(candidate).pipe(Effect.option);
        if (stat._tag === "Some" && stat.value.type === "File") {
          return { path: candidate, fromSource: isSource };
        }
      }
    }
    return yield* new MachineAgentBinaryNotFound({ target });
  });

  return MachineAgentBinary.of({ localTarget: ownTarget, resolve });
});

export const layer = Layer.effect(MachineAgentBinary, make);
