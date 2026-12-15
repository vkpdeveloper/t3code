import { type ComputerUseApp, ComputerUseError, type ThreadId } from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as ChildProcess from "effect/process/ChildProcess";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import * as Stream from "effect/Stream";

import type * as McpClientInput from "../mcp/McpClientInput.ts";

/** What the block list goes by: the name an app shows and, on macOS, its bundle. */
export interface ComputerUseAppIdentity {
  readonly name: string;
  readonly bundlePath: string | null;
  readonly bundleId: string | null;
}

/**
 * Apps no agent may see or use: secret stores, and T3 Code itself, so an agent never answers its
 * own approvals. Names are compared without case, spaces or punctuation, and as prefixes, so
 * "1Password 7" and "T3 Code (Dev)" match. A bundle id ending in "." is a vendor prefix.
 */
const BLOCKED_APPS = [
  { label: "Keychain Access", names: ["keychainaccess"], bundleIds: ["com.apple.keychainaccess"] },
  { label: "Passwords", names: ["passwords"], bundleIds: ["com.apple.passwords"] },
  { label: "1Password", names: ["1password"], bundleIds: ["com.1password.", "com.agilebits."] },
  { label: "Bitwarden", names: ["bitwarden"], bundleIds: ["com.bitwarden."] },
  { label: "Dashlane", names: ["dashlane"], bundleIds: ["com.dashlane."] },
  { label: "LastPass", names: ["lastpass"], bundleIds: ["com.lastpass."] },
  { label: "KeePassXC", names: ["keepassxc"], bundleIds: ["org.keepassxc."] },
  { label: "Enpass", names: ["enpass"], bundleIds: ["in.sinew."] },
  { label: "T3 Code", names: ["t3code"], bundleIds: ["com.t3tools."] },
] as const;

const squash = (text: string) => text.toLowerCase().replace(/[^a-z0-9]/g, "");

/** The outermost `.app` bundle a path is in, such as `/Applications/1Password.app`. */
const bundleOf = (path: string) => /^(.*?\.app)(?:\/|$)/.exec(path)?.[1] ?? null;

/** The `.app` bundle of each process in `ps -o pid=,comm=` output; others are left out. */
export function bundlePathsFromPs(output: string): Map<number, string> {
  const paths = new Map<number, string>();
  for (const line of output.split("\n")) {
    const match = /^\s*(\d+)\s+(.+)$/.exec(line);
    const bundle = match === null ? null : bundleOf(match[2]!);
    if (match !== null && bundle !== null) paths.set(Number(match[1]), bundle);
  }
  return paths;
}

/** The block list entry `app` falls under, if any. `self` is T3 Code's own bundle. */
export function blockedApp(
  app: ComputerUseAppIdentity,
  self: string | null = null,
): string | undefined {
  if (self !== null && app.bundlePath === self) return "T3 Code";
  const names = [
    app.name,
    app.bundlePath
      ?.split("/")
      .at(-1)
      ?.replace(/\.app$/, "") ?? "",
  ]
    .map(squash)
    .filter((name) => name !== "");
  const bundleId = app.bundleId?.toLowerCase();
  return BLOCKED_APPS.find(
    (entry) =>
      names.some((name) => entry.names.some((blocked) => name.startsWith(blocked))) ||
      (bundleId !== undefined &&
        entry.bundleIds.some((id) =>
          id.endsWith(".")
            ? bundleId.startsWith(id)
            : bundleId === id || bundleId.startsWith(`${id}.`),
        )),
  )?.label;
}

/** The running app an agent's `app` names, as the worker finds it: by pid, else by name. */
export function findApp(
  apps: ReadonlyArray<ComputerUseApp>,
  target: string,
): ComputerUseApp | undefined {
  const wanted = target.trim();
  if (/^\d+$/.test(wanted)) return apps.find((app) => app.pid === Number(wanted));
  const lower = wanted.toLowerCase();
  return (
    apps.find((app) => app.name.toLowerCase() === lower) ??
    apps.find((app) => app.name.toLowerCase().includes(lower))
  );
}

const APPROVAL_KEY = "computer-use-app";

export interface ComputerUseAdmission {
  readonly threadId: ThreadId;
  /** The `app` the agent passed: a name, part of one, or a pid. */
  readonly target: string;
  /** The running apps, from `computer_apps`. */
  readonly apps: ReadonlyArray<ComputerUseApp>;
  /** Asks the person to allow an app, as `McpClientInput.askApproval` does. */
  readonly ask: (request: {
    readonly key: string;
    readonly state: string;
    readonly message: string;
  }) => Effect.Effect<McpClientInput.Approval>;
}

/**
 * Decides which apps a thread's agent may use through Computer Use: never one on the block list,
 * and another only once the person allows it for that thread. Allowed apps are kept in memory.
 */
export class ComputerUseAccess extends Context.Service<
  ComputerUseAccess,
  {
    /** `apps` with the ones on the block list marked. */
    readonly markBlocked: (
      apps: ReadonlyArray<ComputerUseApp>,
    ) => Effect.Effect<ReadonlyArray<ComputerUseApp>>;
    /** The app `target` names, once this thread may use it; the first use of each app asks. */
    readonly admit: (
      input: ComputerUseAdmission,
    ) => Effect.Effect<ComputerUseApp, ComputerUseError>;
  }
>()("t3/computer/ComputerUseAccess") {}

const make = Effect.gen(function* () {
  const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
  const platform = yield* HostProcess.Platform;
  const self = bundleOf(yield* HostProcess.ExecutablePath);
  const allowed = new Map<ThreadId, Set<string>>();
  const bundleIds = new Map<string, string | null>();

  /** Trimmed standard output of a command that exits 0, else nothing. */
  const output = (command: string, args: ReadonlyArray<string>) =>
    spawner
      .spawn(
        ChildProcess.make(command, args, { stdin: "ignore", stdout: "pipe", stderr: "ignore" }),
      )
      .pipe(
        Effect.flatMap((child) =>
          Effect.all([Stream.mkString(Stream.decodeText(child.stdout)), child.exitCode], {
            concurrency: 2,
          }),
        ),
        Effect.map(([stdout, exitCode]) => (exitCode === 0 ? stdout.trim() : undefined)),
        Effect.scoped,
        Effect.timeoutOption("5 seconds"),
        Effect.map((result) => (result._tag === "Some" ? result.value : undefined)),
        Effect.orElseSucceed(() => undefined),
      );

  // Paths are not localized, unlike names: Keychain Access shows as Schlüsselbundverwaltung in German.
  const bundlePaths = Effect.fn("ComputerUseAccess.bundlePaths")(function* (
    apps: ReadonlyArray<ComputerUseApp>,
  ) {
    const pids = apps.flatMap((app) => (app.pid === null ? [] : [app.pid]));
    if (platform !== "darwin" || pids.length === 0) return new Map<number, string>();
    const listed = yield* output("/bin/ps", ["-o", "pid=,comm=", "-p", pids.join(",")]);
    return bundlePathsFromPs(listed ?? "");
  });

  const bundleIdOf = Effect.fn("ComputerUseAccess.bundleIdOf")(function* (bundlePath: string) {
    const known = bundleIds.get(bundlePath);
    if (known !== undefined) return known;
    const read = yield* output("/usr/bin/plutil", [
      "-extract",
      "CFBundleIdentifier",
      "raw",
      "-o",
      "-",
      `${bundlePath}/Contents/Info.plist`,
    ]);
    const bundleId = read === undefined || read === "" ? null : read;
    bundleIds.set(bundlePath, bundleId);
    return bundleId;
  });

  const markBlocked = Effect.fn("ComputerUseAccess.markBlocked")(function* (
    apps: ReadonlyArray<ComputerUseApp>,
  ) {
    const paths = yield* bundlePaths(apps);
    return apps.map((app) => {
      const bundlePath = app.pid === null ? null : (paths.get(app.pid) ?? null);
      return blockedApp({ name: app.name, bundlePath, bundleId: null }, self) === undefined
        ? app
        : { ...app, blocked: true };
    });
  });

  const admit = Effect.fn("ComputerUseAccess.admit")(function* ({
    threadId,
    target,
    apps,
    ask,
  }: ComputerUseAdmission) {
    const app = findApp(apps, target);
    if (app === undefined) {
      const running = apps
        .slice(0, 30)
        .map((entry) => entry.name)
        .join(", ");
      return yield* new ComputerUseError({
        reason: "appNotFound",
        detail: `No running app is named "${target.trim()}". Running: ${running || "none with accessibility"}. Start it from the shell first if it is closed.`,
      });
    }
    const bundlePath = app.pid === null ? null : ((yield* bundlePaths([app])).get(app.pid) ?? null);
    const bundleId = bundlePath === null ? null : yield* bundleIdOf(bundlePath);
    const blocked = blockedApp({ name: app.name, bundlePath, bundleId }, self);
    if (blocked !== undefined) {
      return yield* new ComputerUseError({
        reason: "blocked",
        detail:
          blocked === "T3 Code"
            ? "Computer Use never works in T3 Code itself. Do not try again; do this through T3 Code's own tools, or ask the user."
            : `Computer Use never works in ${blocked} or other password managers, so passwords and secrets stay out of reach. Do not try again; ask the user to do this part themselves.`,
      });
    }

    const key = bundleId ?? bundlePath ?? `name:${app.name.toLowerCase()}`;
    const forThread = allowed.get(threadId) ?? new Set<string>();
    if (forThread.has(key)) return app;
    const answer = yield* ask({
      key: APPROVAL_KEY,
      state: `computer-use-app:${key}`,
      message: `Let the agent see and use ${app.name}?`,
    });
    switch (answer) {
      case "accepted":
        forThread.add(key);
        allowed.set(threadId, forThread);
        return app;
      case "asked":
        // Never read: the question is this call's answer.
        return yield* new ComputerUseError({
          reason: "notAllowed",
          detail: "Waiting for approval.",
        });
      case "declined":
        return yield* new ComputerUseError({
          reason: "notAllowed",
          detail: `The user did not allow Computer Use in ${app.name}. Do not try again; ask the user how they want to go on.`,
        });
      case "unconfirmed":
        return yield* new ComputerUseError({
          reason: "notAllowed",
          detail: `T3 Code has no approval from the user to use ${app.name}. Ask the user before you try again.`,
        });
      case "unavailable":
        return yield* new ComputerUseError({
          reason: "notAllowed",
          detail: `Computer Use asks the user before it uses each app, and this agent cannot show that question, so it cannot use ${app.name}. Tell the user.`,
        });
    }
  });

  return ComputerUseAccess.of({ markBlocked, admit });
});

export const layer = Layer.effect(ComputerUseAccess, make);
