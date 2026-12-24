import {
  BOT_PET_FAILURE_DETAIL_MAX_LENGTH,
  BOT_PET_IMAGE_TIMEOUT_MINUTES,
  type BotPetDrawFailure,
  ImageGenerationFailedError,
  ImageGenerationUnavailableError,
} from "@t3tools/contracts/botPets";
import type { CodexSettings } from "@t3tools/contracts/settings";
import * as ChildProcess from "effect/process/ChildProcess";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import type { ProviderImageGeneration } from "@t3tools/provider-core/server/driver";
import { expandHomePath } from "@t3tools/provider-core/server/pathExpansion";
import * as HostProcess from "@t3tools/shared/HostProcess";
import { resolveSpawnCommand } from "@t3tools/shared/shell";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Stream from "effect/Stream";
import { parse as parseToml } from "smol-toml";

import { codexAppServerEnvironment } from "../../provider/CodexProvider.ts";
import {
  codexEnabledMcpServers,
  codexExecArgsWithMcpServersOff,
  codexExecLaunchArgs,
  codexMcpListLaunchArgs,
  resolveCodexLaunchArgs,
} from "../../provider/codexLaunchArgs.ts";

const GENERATE_TIMEOUT = Duration.minutes(BOT_PET_IMAGE_TIMEOUT_MINUTES);
// Drawing needs little thought, and a low effort keeps each image quick.
const REASONING_EFFORT = "low";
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

const CodexExecEvent = Schema.fromJsonString(
  Schema.Union([
    Schema.Struct({ type: Schema.Literal("error"), message: Schema.String }),
    Schema.Struct({
      type: Schema.Literal("turn.failed"),
      error: Schema.Struct({ message: Schema.String }),
    }),
    Schema.Struct({
      type: Schema.Literal("item.completed"),
      item: Schema.Struct({ type: Schema.Literal("agent_message"), text: Schema.String }),
    }),
  ]),
);
const decodeCodexExecEvent = Schema.decodeUnknownOption(CodexExecEvent);

/** The errors `codex exec --json` reported, and its last reply. */
const codexExecMessages = (stdout: string) => {
  const errors: Array<string> = [];
  let reply: string | undefined;
  for (const line of stdout.split("\n")) {
    const event = decodeCodexExecEvent(line);
    if (Option.isNone(event)) continue;
    const { value } = event;
    if (value.type === "error") errors.push(value.message);
    if (value.type === "turn.failed") errors.push(value.error.message);
    if (value.type === "item.completed") reply = value.item.text;
  }
  return { errors, reply };
};

/**
 * Error output fit to show and log: escape codes, home paths and anything shaped like a key or
 * token removed, keeping the end, where the reason usually is.
 */
export const codexFailureExcerpt = (text: string, homeDirectory: string) => {
  const cleaned = text
    .replace(/\u001b\[[0-9;]*[A-Za-z]/gu, "")
    .replaceAll(homeDirectory, "~")
    .replace(/\b(Bearer|Basic)\s+\S+/giu, "$1 [redacted]")
    .replace(
      /\b((?:api[_-]?key|access[_-]?token|refresh[_-]?token|token|secret|password)["']?\s*[:=]\s*["']?)[^\s"',}]+/giu,
      "$1[redacted]",
    )
    .replace(/\b(?:sk|rk|pk|ghp|gho|ghs|github_pat|xox[abpr])[-_][\w-]{8,}/gu, "[redacted]")
    .replace(/\beyJ[\w-]+\.[\w-]+\.[\w-]+/gu, "[redacted]")
    .replace(/[\w+/=-]{40,}/gu, "[redacted]")
    .split("\n")
    .map((line) => line.trimEnd())
    .filter((line) => line.trim() !== "")
    .join("\n");
  return cleaned.length > BOT_PET_FAILURE_DETAIL_MAX_LENGTH
    ? `…${cleaned.slice(-(BOT_PET_FAILURE_DETAIL_MAX_LENGTH - 1))}`
    : cleaned;
};

const FAILURE_PATTERNS: ReadonlyArray<readonly [BotPetDrawFailure, RegExp]> = [
  ["usage-limit", /usage limit|rate.?limit|too many requests|\b429\b|quota|credits/iu],
  [
    "signed-out",
    /\b401\b|unauthori[sz]ed|not (?:logged|signed) in|log ?in again|sign ?in again|refresh token|token (?:has )?expired|authenticat/iu,
  ],
  [
    "model-unsupported",
    /model.{0,80}(?:not supported|unsupported|does not support|doesn't support|not available|not allowed|does not exist|not found)|unsupported model/iu,
  ],
  ["image-generation-off", /image[_ ]generation.{0,40}(?:disabled|not enabled|off|unavailable)/iu],
  [
    "network",
    /ENOTFOUND|ECONNREFUSED|ECONNRESET|ETIMEDOUT|EAI_AGAIN|network|stream disconnected|connection (?:reset|refused|closed|error)|error sending request|failed to connect|dns/iu,
  ],
];

/** Why a `codex exec` run that drew nothing failed, from what it printed. */
export const classifyCodexDrawFailure = (output: string): BotPetDrawFailure =>
  FAILURE_PATTERNS.find(([, pattern]) => pattern.test(output))?.[0] ?? "codex-error";

/** The model `--model`, `-m` or `-c model=` in exec launch args names. Null when none does. */
const launchArgsModel = (args: ReadonlyArray<string>) => {
  let model: string | null = null;
  args.forEach((arg, index) => {
    const next = args[index + 1];
    if ((arg === "-m" || arg === "--model") && next !== undefined) model = next;
    if (arg.startsWith("--model=")) model = arg.slice("--model=".length);
    const config = (arg === "-c" || arg === "--config") && next !== undefined ? next : null;
    const match = config === null ? null : /^model\s*=\s*"?([^"]+)"?$/u.exec(config.trim());
    if (match) model = match[1]!;
  });
  return model;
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
    Effect.tapError((cause) =>
      Effect.logDebug("Codex image generation is unavailable.", { cause }),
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

  const execLaunchArgs = codexExecLaunchArgs(launchArgs);

  // `codex exec` without `--model` uses the model config.toml names, or else its own default. A
  // profile can name another, so with one the model is left unknown.
  const runSettings = Effect.gen(function* () {
    const fromArgs = launchArgsModel(execLaunchArgs);
    if (fromArgs !== null) return fromArgs;
    if (execLaunchArgs.some((arg) => arg === "-p" || arg.startsWith("--profile"))) return undefined;
    const text = yield* fileSystem
      .readFileString(path.join(codexHome, "config.toml"))
      .pipe(Effect.option);
    if (Option.isNone(text)) return undefined;
    const config = yield* Effect.try({
      try: (): unknown => parseToml(text.value),
      catch: () => undefined,
    }).pipe(Effect.orElseSucceed(() => undefined));
    return typeof config === "object" &&
      config !== null &&
      "model" in config &&
      typeof config.model === "string" &&
      config.model.trim() !== ""
      ? config.model.trim()
      : undefined;
  }).pipe(
    Effect.map((model) => ({ model, reasoningEffort: REASONING_EFFORT })),
    Effect.withSpan("CodexImageGeneration.runSettings"),
  );

  const generate: ProviderImageGeneration["generate"] = Effect.fn("CodexImageGeneration.generate")(
    function* (input) {
      const mcpServers = yield* enabledMcpServers(input.cwd);
      const result = yield* run(
        [
          "exec",
          ...input.imagePaths.flatMap((imagePath) => ["--image", imagePath]),
          ...codexExecArgsWithMcpServersOff(execLaunchArgs, mcpServers),
          ...CODEX_QUIET_ARGS,
          "--json",
          "--ephemeral",
          "--skip-git-repo-check",
          "-s",
          "read-only",
          "--config",
          `model_reasoning_effort="${REASONING_EFFORT}"`,
          "-",
        ],
        { cwd: input.cwd, stdin: input.prompt },
      ).pipe(
        Effect.mapError(
          (cause) =>
            new ImageGenerationFailedError({
              stage: "spawn",
              reason: "codex-unavailable",
              detail: codexFailureExcerpt(String(cause), homeDirectory),
              cause,
            }),
        ),
        Effect.timeoutOption(GENERATE_TIMEOUT),
      );
      if (Option.isNone(result)) {
        return yield* new ImageGenerationFailedError({ stage: "timeout", reason: "timeout" });
      }
      const { stdout, stderr, exitCode } = result.value;
      const { errors, reply } = codexExecMessages(stdout);
      const threadId = codexExecThreadId(stdout);
      if (exitCode !== 0 || threadId === undefined) {
        // Codex reports a failed turn in its events; stderr holds the rest, such as a bad flag.
        const said =
          errors.length > 0 ? errors.join("\n") : stderr.split("\n").slice(-12).join("\n");
        const detail = codexFailureExcerpt(
          said.trim() === "" ? `codex exited with code ${exitCode}` : said,
          homeDirectory,
        );
        return yield* new ImageGenerationFailedError({
          stage: "exit",
          reason: classifyCodexDrawFailure(`${errors.join("\n")}\n${stderr}`),
          detail,
          cause: new Error(detail),
        });
      }
      return yield* readGeneratedImage(threadId).pipe(
        Effect.mapError((error) =>
          error.stage === "no-image"
            ? new ImageGenerationFailedError({
                stage: "no-image",
                reason: "no-image",
                ...(reply === undefined
                  ? {}
                  : { detail: codexFailureExcerpt(reply, homeDirectory) }),
              })
            : error,
        ),
      );
    },
  );

  return { checkAvailable, runSettings, generate } satisfies ProviderImageGeneration;
});
