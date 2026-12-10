import {
  BOT_PET_IMAGE_TIMEOUT_MINUTES,
  type CodexSettings,
  ImageGenerationFailedError,
  ImageGenerationUnavailableError,
} from "@t3tools/contracts";
import type { ProviderImageGeneration } from "@t3tools/provider-core/server/driver";
import { expandHomePath } from "@t3tools/provider-core/server/pathExpansion";
import * as HostProcess from "@t3tools/shared/HostProcess";
import { resolveSpawnCommand } from "@t3tools/shared/shell";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Stream from "effect/Stream";
import { ChildProcess, ChildProcessSpawner } from "effect/process";

import { codexAppServerEnvironment } from "../../provider/CodexProvider.ts";
import {
  codexEnabledMcpServers,
  codexExecArgsWithMcpServersOff,
  codexExecLaunchArgs,
  codexMcpListLaunchArgs,
  resolveCodexLaunchArgs,
} from "../../provider/codexLaunchArgs.ts";

const GENERATE_TIMEOUT = Duration.minutes(BOT_PET_IMAGE_TIMEOUT_MINUTES);
const FEATURES_TIMEOUT = "15 seconds";
// Plugins, apps and hooks could act on a prompt that only asks for an image.
const CODEX_QUIET_ARGS = [
  "--config",
  "features.connectors=false",
  "--config",
  "features.plugins=false",
  "--config",
  "features.apps=false",
  "--config",
  "features.codex_hooks=false",
  "--config",
  "features.hooks=false",
] as const;

/** `codex features list` prints `name  stage  enabled` per line. */
const codexImageGenerationEnabled = (featuresOutput: string) =>
  featuresOutput.split("\n").some((line) => /^image_generation\s+.*\btrue\s*$/u.test(line.trim()));

/** `codex exec --json` names its thread first; generated images are saved under that id. */
const codexExecThreadId = (stdout: string) => {
  for (const line of stdout.split("\n")) {
    const match = /"type"\s*:\s*"thread\.started".*"thread_id"\s*:\s*"([\w-]+)"/u.exec(line);
    if (match) return match[1];
  }
  return undefined;
};

/**
 * Drives Codex image generation with a hidden, ephemeral `codex exec` run. Codex saves what its
 * image tool draws to `$CODEX_HOME/generated_images/<thread id>/`, which is the only place the
 * image is reported in exec mode, so the run's thread id leads to the file.
 */
export const makeCodexImageGeneration = Effect.fn("makeCodexImageGeneration")(function* (
  config: CodexSettings,
  environment: NodeJS.ProcessEnv,
) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
  const homeDirectory = yield* HostProcess.HomeDirectory;
  const binary = config.binaryPath || "codex";
  const launchArgs = resolveCodexLaunchArgs(config.launchArgs, environment);
  const env = {
    ...codexAppServerEnvironment(environment),
    ...(config.homePath ? { CODEX_HOME: expandHomePath(config.homePath, homeDirectory) } : {}),
  };
  const codexHome = env.CODEX_HOME?.trim() || path.join(homeDirectory, ".codex");

  const run = Effect.fn("CodexImageGeneration.run")(function* (
    args: ReadonlyArray<string>,
    options: { cwd: string; stdin?: string },
  ) {
    const spawnCommand = yield* resolveSpawnCommand(binary, args, { env });
    const child = yield* spawner.spawn(
      ChildProcess.make(spawnCommand.command, spawnCommand.args, {
        env,
        cwd: options.cwd,
        shell: spawnCommand.shell,
        ...(options.stdin === undefined
          ? {}
          : { stdin: { stream: Stream.encodeText(Stream.make(options.stdin)) } }),
        forceKillAfter: "1 second",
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
    return { stdout, stderr, exitCode };
  }, Effect.scoped);

  const checkAvailable = run([...codexMcpListLaunchArgs(launchArgs), "features", "list"], {
    cwd: homeDirectory,
  }).pipe(
    Effect.timeoutOption(FEATURES_TIMEOUT),
    Effect.flatMap((result) =>
      Option.isSome(result) &&
      result.value.exitCode === 0 &&
      codexImageGenerationEnabled(result.value.stdout)
        ? Effect.void
        : Effect.fail(new ImageGenerationUnavailableError()),
    ),
    Effect.mapError(() => new ImageGenerationUnavailableError()),
    Effect.withSpan("CodexImageGeneration.checkAvailable"),
  );

  const readGeneratedImage = Effect.fn("CodexImageGeneration.readGeneratedImage")(function* (
    threadId: string,
  ) {
    const directory = path.join(codexHome, "generated_images", threadId);
    const names = yield* fileSystem
      .readDirectory(directory)
      .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
    const images = yield* Effect.forEach(
      names.filter((name) => name.toLowerCase().endsWith(".png")),
      (name) =>
        fileSystem.stat(path.join(directory, name)).pipe(
          Effect.map((info) => ({
            name,
            modified: Option.match(info.mtime, {
              onNone: () => 0,
              onSome: (modified) => modified.getTime(),
            }),
          })),
        ),
    ).pipe(Effect.mapError((cause) => new ImageGenerationFailedError({ stage: "read", cause })));
    const newest = images.toSorted((left, right) => right.modified - left.modified)[0];
    if (newest === undefined) return yield* new ImageGenerationFailedError({ stage: "no-image" });
    const bytes = yield* fileSystem
      .readFile(path.join(directory, newest.name))
      .pipe(Effect.mapError((cause) => new ImageGenerationFailedError({ stage: "read", cause })));
    yield* fileSystem.remove(directory, { recursive: true }).pipe(Effect.ignore);
    return bytes;
  });

  // The user's MCP servers could act on a prompt that only asks for an image, so they go off too.
  const enabledMcpServers = (cwd: string) =>
    run([...codexMcpListLaunchArgs(launchArgs), ...CODEX_QUIET_ARGS, "mcp", "list", "--json"], {
      cwd,
    }).pipe(
      Effect.timeoutOption(FEATURES_TIMEOUT),
      Effect.mapError((cause) => new ImageGenerationFailedError({ stage: "spawn", cause })),
      Effect.flatMap((result) =>
        Option.isSome(result) && result.value.exitCode === 0
          ? codexEnabledMcpServers(result.value.stdout).pipe(
              Effect.mapError((cause) => new ImageGenerationFailedError({ stage: "spawn", cause })),
            )
          : Effect.fail(new ImageGenerationFailedError({ stage: "spawn" })),
      ),
    );

  const generate: ProviderImageGeneration["generate"] = Effect.fn("CodexImageGeneration.generate")(
    function* (input) {
      const mcpServers = yield* enabledMcpServers(input.cwd);
      const result = yield* run(
        [
          "exec",
          ...input.imagePaths.flatMap((imagePath) => ["--image", imagePath]),
          ...codexExecArgsWithMcpServersOff(codexExecLaunchArgs(launchArgs), mcpServers),
          ...CODEX_QUIET_ARGS,
          "--json",
          "--ephemeral",
          "--skip-git-repo-check",
          "-s",
          "read-only",
          "--config",
          'model_reasoning_effort="low"',
          "-",
        ],
        { cwd: input.cwd, stdin: input.prompt },
      ).pipe(
        Effect.mapError((cause) => new ImageGenerationFailedError({ stage: "spawn", cause })),
        Effect.timeoutOption(GENERATE_TIMEOUT),
      );
      if (Option.isNone(result)) {
        return yield* new ImageGenerationFailedError({ stage: "timeout" });
      }
      const threadId = codexExecThreadId(result.value.stdout);
      if (result.value.exitCode !== 0 || threadId === undefined) {
        return yield* new ImageGenerationFailedError({
          stage: "exit",
          cause: new Error(result.value.stderr.trim().slice(-2_000)),
        });
      }
      return yield* readGeneratedImage(threadId);
    },
  );

  return { checkAvailable, generate } satisfies ProviderImageGeneration;
});
