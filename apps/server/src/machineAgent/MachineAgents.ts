import * as NodeOS from "node:os";

import {
  LOCAL_MACHINE_CARD_ID,
  MACHINE_AGENT_PROTOCOL_VERSION,
  MACHINE_AGENT_VERSION,
  MachineAgentError,
  MachineAgentMessage,
  type MachineAction,
  type MachineAgentHello,
  type MachineCard,
  type MachineHistoryPoint,
  type MachineRefreshKind,
  type MachineSnapshot,
  type MachinesAddInput,
  type MachinesStreamEvent,
} from "@t3tools/contracts/machineAgent";
import type { MachineHostConfig } from "@t3tools/contracts/machineHosts";
import type { HostPressure } from "@t3tools/contracts/resourceTelemetry";
import * as ChildProcess from "effect/process/ChildProcess";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import * as Deferred from "effect/Deferred";
import * as Clock from "effect/Clock";
import * as Config from "effect/Config";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Exit from "effect/Exit";
import * as FiberHandle from "effect/FiberHandle";
import * as FiberMap from "effect/FiberMap";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as PubSub from "effect/PubSub";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";
import * as Scope from "effect/Scope";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as Ndjson from "effect/encoding/Ndjson";
import { baseSshArgs, buildSshHostSpecEffect, resolveSshCommand } from "@t3tools/ssh/command";
import { readTailscalePeerPath } from "@t3tools/tailscale";

import packageJson from "../../package.json" with { type: "json" };
import * as ServerConfig from "../config.ts";
import {
  CALM,
  nextPressureLevels,
  roundCoarsely,
  type PressureLevels,
} from "../resourceTelemetry/HostResources.ts";
import { ServerSettingsService } from "../serverSettings.ts";
import { subscribeBeforeSnapshot } from "../utils/subscribeBeforeSnapshot.ts";
import * as MachineAgentBinary from "./MachineAgentBinary.ts";
import {
  MachineAgentInstaller,
  isOlderAgentVersion,
  sshTargetFromString,
  type MachineLocation,
} from "./MachineAgentInstaller.ts";

const SAMPLE_INTERVAL_MS = 5_000;
const HISTORY_WINDOW_MS = 60 * 60_000;
// Matches the agent's history buckets, so a reconnect does not change the graph's density.
const HISTORY_STEP_MS = 30_000;
const PING_INTERVAL = "30 seconds";
// Several missed samples: the link is dead even if ssh has not noticed yet.
const STALL_TIMEOUT = "20 seconds";
const REQUEST_TIMEOUT = "60 seconds";
// Keeps connections up across a quick reload or route change.
const IDLE_LINGER = "60 seconds";
const TAILSCALE_INTERVAL = "60 seconds";
const MIN_RETRY_MS = 2_000;
const MAX_RETRY_MS = 60_000;
const STDERR_TAIL = 2_000;

type AgentCommand =
  | { readonly type: "subscribe"; readonly intervalMs: number }
  | { readonly type: "readHistory"; readonly requestId: string; readonly windowMs: number }
  | { readonly type: "refresh"; readonly requestId: string; readonly what: MachineRefreshKind }
  | {
      readonly type: "configure";
      readonly worktreeRoots: ReadonlyArray<string>;
      readonly watchedServices: ReadonlyArray<string>;
    }
  | (MachineAction & { readonly requestId: string });

/** The agent is missing or older than the bundled one, so connecting should install it. */
class AgentNeedsInstall extends Schema.TaggedError<AgentNeedsInstall>()("AgentNeedsInstall", {
  message: Schema.String,
}) {}

interface Entry {
  readonly id: string;
  readonly kind: MachineCard["kind"];
  readonly label: string;
  readonly location: MachineLocation;
  readonly watchedServices: ReadonlyArray<string>;
  /** A source build runs as is; installing it would replace a user's real agent. */
  readonly installable: boolean;
}

interface CardState {
  readonly card: MachineCard;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
  readonly levels: PressureLevels;
}

interface Link {
  readonly send: (command: AgentCommand) => Effect.Effect<void, MachineAgentError>;
}

const decodeMessage = Schema.decodeUnknownEffect(MachineAgentMessage);

const emptyCard = (entry: Entry): MachineCard => ({
  id: entry.id,
  kind: entry.kind,
  label: entry.label,
  hostname: entry.kind === "local" ? NodeOS.hostname() : null,
  status: "connecting",
  error: null,
  agentVersion: null,
  osName: null,
  kernel: null,
  t3Version: entry.kind === "local" ? packageJson.version : null,
  snapshot: null,
  slow: null,
  pressure: null,
  threads: [],
  latencyMs: null,
  tailscale: null,
});

function pressureFrom(
  previous: PressureLevels,
  snapshot: MachineSnapshot,
): { levels: PressureLevels; pressure: HostPressure } {
  const { cpu, memory } = snapshot;
  const disk = snapshot.disks.reduce<MachineSnapshot["disks"][number] | null>(
    (fullest, next) => (fullest === null || next.freeBytes < fullest.freeBytes ? next : fullest),
    null,
  );
  const levels = nextPressureLevels(previous, {
    memorySome: memory.pressureSome10,
    memoryFull: memory.pressureFull10,
    agentsMemoryFull: null,
    memoryAvailableShare: memory.totalBytes > 0 ? memory.availableBytes / memory.totalBytes : null,
    darwinMemoryLevel: memory.darwinPressureLevel,
    cpuSome: cpu.pressureSome60,
    ioFull: snapshot.ioPressureFull60,
    loadPerCpu: cpu.loadAverage === null ? null : cpu.loadAverage[0] / cpu.count,
    cpuIdle: cpu.utilization === null ? null : 1 - cpu.utilization,
    diskFreeBytes: disk?.freeBytes ?? null,
    diskTotalBytes: disk?.totalBytes ?? null,
  });
  return {
    levels,
    pressure: {
      ...levels,
      diskFreeBytes: levels.disk === "none" || disk === null ? null : roundCoarsely(disk.freeBytes),
      heaviestAgents: [],
    },
  };
}

/** A settings id from a label: lowercase letters, digits and dashes, unique among `taken`. */
function machineHostId(label: string, taken: ReadonlySet<string>): string {
  const base =
    label
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, "-")
      .replace(/^[-_]+|-+$/g, "")
      .slice(0, 100) || "machine";
  let id = base;
  for (let suffix = 2; taken.has(id); suffix++) id = `${base}-${suffix}`;
  return id;
}

const sshEntry = (host: MachineHostConfig): Entry => ({
  id: host.id,
  kind: "ssh",
  label: host.label,
  location: { kind: "ssh", target: sshTargetFromString(host.target) },
  watchedServices: host.watchedServices ?? [],
  installable: true,
});

export class MachineAgents extends Context.Service<
  MachineAgents,
  {
    /** Every machine's card, then changes. Connections run while anyone listens. */
    readonly stream: Stream.Stream<MachinesStreamEvent>;
    /** Installs the agent on an SSH host, then keeps it in settings. */
    readonly add: (input: MachinesAddInput) => Effect.Effect<MachineHostConfig, MachineAgentError>;
    /** Forgets an SSH host and uninstalls its agent when it can be reached. */
    readonly remove: (id: string) => Effect.Effect<void, MachineAgentError>;
    readonly refresh: (
      id: string,
      what: MachineRefreshKind,
    ) => Effect.Effect<void, MachineAgentError>;
    readonly action: (id: string, action: MachineAction) => Effect.Effect<void, MachineAgentError>;
  }
>()("t3/machineAgent/MachineAgents") {}

const make = Effect.gen(function* () {
  const installer = yield* MachineAgentInstaller;
  const binary = yield* MachineAgentBinary.MachineAgentBinary;
  const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
  const settings = yield* ServerSettingsService;
  const config = yield* ServerConfig.ServerConfig;
  const layerScope = yield* Effect.scope;

  const cards = yield* Ref.make(new Map<string, CardState>());
  const links = yield* Ref.make(new Map<string, Link>());
  const pending = yield* Ref.make(new Map<string, Deferred.Deferred<void, MachineAgentError>>());
  const events = yield* PubSub.unbounded<MachinesStreamEvent>();
  // Held while changing cards and publishing, so a new subscriber's snapshot never misses or repeats a change.
  const cardsLock = yield* Semaphore.make(1);
  const requestCounter = yield* Ref.make(0);

  const nextRequestId = (prefix: string) =>
    Ref.updateAndGet(requestCounter, (count) => count + 1).pipe(
      Effect.map((count) => `${prefix}-${count}`),
    );

  const publishCard = (
    id: string,
    change: (state: CardState) => CardState,
    history?: ReadonlyArray<MachineHistoryPoint>,
  ) =>
    cardsLock.withPermits(1)(
      Effect.gen(function* () {
        const current = (yield* Ref.get(cards)).get(id);
        if (current === undefined) return;
        const next = change(current);
        if (next === current && history === undefined) return;
        yield* Ref.update(cards, (map) => new Map(map).set(id, next));
        yield* PubSub.publish(events, {
          type: "card",
          card: next.card,
          ...(history === undefined ? {} : { history }),
        });
      }),
    );

  const setStatus = (id: string, status: MachineCard["status"], error: string | null = null) =>
    publishCard(id, (state) => ({
      ...state,
      card: {
        ...state.card,
        status,
        error,
        ...(status === "online" ? {} : { latencyMs: null }),
      },
    }));

  const publishSample = (id: string, snapshot: MachineSnapshot) =>
    cardsLock.withPermits(1)(
      Effect.gen(function* () {
        const current = (yield* Ref.get(cards)).get(id);
        if (current === undefined) return;
        const { levels, pressure } = pressureFrom(current.levels, snapshot);
        const last = current.history.at(-1);
        const point =
          last === undefined || snapshot.sampledAt - last.sampledAt >= HISTORY_STEP_MS
            ? {
                sampledAt: snapshot.sampledAt,
                cpuUtilization: snapshot.cpu.utilization,
                memoryUsedBytes: snapshot.memory.totalBytes - snapshot.memory.availableBytes,
              }
            : null;
        const history =
          point === null
            ? current.history
            : [
                ...current.history.filter(
                  (entry) => entry.sampledAt > snapshot.sampledAt - HISTORY_WINDOW_MS,
                ),
                point,
              ];
        yield* Ref.update(cards, (map) =>
          new Map(map).set(id, {
            levels,
            history,
            card: { ...current.card, snapshot, pressure },
          }),
        );
        yield* PubSub.publish(events, {
          type: "sample",
          id,
          snapshot,
          pressure,
          latencyMs: current.card.latencyMs,
          point,
        });
      }),
    );

  const settle = Effect.fn("MachineAgents.settle")(function* (
    requestId: string,
    result: Exit.Exit<void, MachineAgentError>,
  ) {
    const deferred = (yield* Ref.get(pending)).get(requestId);
    if (deferred !== undefined) yield* Deferred.done(deferred, result);
  });

  /** The host ssh connects to for an alias, which is what Tailscale knows the machine by. */
  const sshHostname = Effect.fn("MachineAgents.sshHostname")(
    function* (location: MachineLocation) {
      if (location.kind !== "ssh") return null;
      const hostSpec = yield* buildSshHostSpecEffect(location.target);
      const ssh = yield* resolveSshCommand;
      const output = yield* spawner.string(
        ChildProcess.make(ssh, [
          ...baseSshArgs(location.target, { batchMode: "yes" }),
          "-G",
          "--",
          hostSpec,
        ]),
      );
      return /^hostname (.+)$/m.exec(output)?.[1]?.trim() ?? null;
    },
    Effect.orElseSucceed(() => null),
  );

  const watchTailscale = Effect.fn("MachineAgents.watchTailscale")(function* (entry: Entry) {
    const host = yield* sshHostname(entry.location);
    if (host === null) return;
    return yield* Effect.forever(
      readTailscalePeerPath(host).pipe(
        Effect.provideService(ChildProcessSpawner.ChildProcessSpawner, spawner),
        Effect.orElseSucceed(() => null),
        Effect.flatMap((tailscale) =>
          publishCard(entry.id, (state) =>
            state.card.tailscale?.direct === tailscale?.direct &&
            state.card.tailscale?.relay === tailscale?.relay
              ? state
              : { ...state, card: { ...state.card, tailscale } },
          ),
        ),
        Effect.andThen(Effect.sleep(TAILSCALE_INTERVAL)),
      ),
    );
  });

  /** One `attach` session. Fails when it ends, saying whether connecting should install first. */
  const attachOnce = (entry: Entry, connected: Ref.Ref<boolean>) =>
    Effect.scoped(
      Effect.gen(function* () {
        const command = yield* installer.attachCommand(entry.location);
        const handle = yield* Effect.acquireRelease(
          spawner
            .spawn(command)
            .pipe(Effect.mapError((cause) => new MachineAgentError({ message: cause.message }))),
          (child) => child.kill().pipe(Effect.ignore),
        );
        const stderr = yield* Ref.make("");
        yield* handle.stderr.pipe(
          Stream.decodeText(),
          Stream.runForEach((chunk) =>
            Ref.update(stderr, (tail) => (tail + chunk).slice(-STDERR_TAIL)),
          ),
          Effect.ignore,
          Effect.forkScoped,
        );

        const writeLock = yield* Semaphore.make(1);
        const send = (agentCommand: AgentCommand) =>
          writeLock
            .withPermits(1)(
              Stream.run(
                Stream.encodeText(
                  Stream.make(
                    `${JSON.stringify({ v: MACHINE_AGENT_PROTOCOL_VERSION, ...agentCommand })}\n`,
                  ),
                ),
                handle.stdin,
              ),
            )
            .pipe(
              Effect.tapError((cause) =>
                Effect.logDebug("Could not write to the machine agent.", { cause }),
              ),
              Effect.mapError(
                () => new MachineAgentError({ message: "The connection to the machine closed." }),
              ),
            );
        const pings = new Map<string, number>();
        const ping = Effect.gen(function* () {
          const requestId = yield* nextRequestId("ping");
          pings.set(requestId, yield* Clock.currentTimeMillis);
          yield* send({ type: "readHistory", requestId, windowMs: 0 });
        });

        const onHello = Effect.fn("MachineAgents.onHello")(function* (hello: MachineAgentHello) {
          const outdated =
            hello.protocolVersion !== MACHINE_AGENT_PROTOCOL_VERSION ||
            isOlderAgentVersion(hello.agentVersion, MACHINE_AGENT_VERSION);
          if (outdated && entry.installable) {
            return yield* new AgentNeedsInstall({
              message: `The agent on ${entry.label} is version ${hello.agentVersion}.`,
            });
          }
          if (hello.protocolVersion !== MACHINE_AGENT_PROTOCOL_VERSION) {
            return yield* new MachineAgentError({
              message: `The agent on ${entry.label} speaks protocol ${hello.protocolVersion}.`,
            });
          }
          yield* Ref.set(connected, true);
          yield* Ref.update(links, (map) => new Map(map).set(entry.id, { send }));
          yield* publishCard(entry.id, (state) => ({
            ...state,
            card: {
              ...state.card,
              status: "online",
              error: null,
              label:
                entry.kind === "local" ? (hello.hostname ?? state.card.label) : state.card.label,
              hostname: hello.hostname ?? state.card.hostname ?? null,
              agentVersion: hello.agentVersion,
              osName: hello.osName,
              kernel: hello.kernel,
            },
          }));
          yield* send({
            type: "configure",
            worktreeRoots: entry.kind === "local" ? [config.worktreesDir] : [],
            watchedServices: entry.watchedServices,
          });
          yield* send({ type: "subscribe", intervalMs: SAMPLE_INTERVAL_MS });
          yield* send({
            type: "readHistory",
            requestId: yield* nextRequestId("history"),
            windowMs: HISTORY_WINDOW_MS,
          });
          yield* ping;
          yield* Effect.forkScoped(
            Effect.forever(Effect.delay(ping, PING_INTERVAL)).pipe(Effect.ignore),
          );
          yield* Effect.forkScoped(watchTailscale(entry));
        });

        const onMessage = (message: MachineAgentMessage) => {
          switch (message.type) {
            case "hello":
              return onHello(message);
            case "snapshot": {
              const { v: _v, type: _type, ...snapshot } = message;
              return publishSample(entry.id, snapshot);
            }
            case "slow": {
              const { v: _v, type: _type, ...slow } = message;
              return publishCard(entry.id, (state) => ({
                ...state,
                card: { ...state.card, slow },
              }));
            }
            case "history": {
              const sentAt = pings.get(message.requestId);
              if (sentAt !== undefined) {
                pings.delete(message.requestId);
                return Clock.currentTimeMillis.pipe(
                  Effect.flatMap((now) =>
                    publishCard(entry.id, (state) => ({
                      ...state,
                      card: { ...state.card, latencyMs: Math.max(0, now - sentAt) },
                    })),
                  ),
                );
              }
              return publishCard(
                entry.id,
                (state) => ({ ...state, history: message.points }),
                message.points,
              );
            }
            case "done":
              return settle(message.requestId, Exit.void);
            case "error":
              return message.requestId === null
                ? Effect.logWarning("Machine agent reported an error", {
                    machine: entry.id,
                    message: message.message,
                  })
                : settle(
                    message.requestId,
                    Exit.fail(new MachineAgentError({ message: message.message })),
                  );
          }
        };

        yield* Effect.addFinalizer(() =>
          Ref.update(links, (map) => {
            const next = new Map(map);
            next.delete(entry.id);
            return next;
          }),
        );
        yield* handle.stdout.pipe(
          Stream.pipeThroughChannel(Ndjson.decode({ ignoreEmptyLines: true })),
          Stream.timeout(STALL_TIMEOUT),
          Stream.mapEffect((value) =>
            decodeMessage(value).pipe(
              Effect.tapError((cause) =>
                Effect.logWarning("Ignoring an unreadable machine agent message", {
                  machine: entry.id,
                  cause,
                }),
              ),
              Effect.option,
            ),
          ),
          Stream.runForEach((message) =>
            Option.isSome(message) ? onMessage(message.value) : Effect.void,
          ),
          Effect.catchTags({
            PlatformError: (cause) =>
              Effect.logDebug("Machine agent output ended", { machine: entry.id, cause }),
          }),
        );

        // The stream ended: the agent exited, ssh dropped, or samples stopped arriving.
        const exitCode = yield* handle.exitCode.pipe(Effect.timeout("2 seconds"), Effect.option);
        const tail = (yield* Ref.get(stderr)).trim();
        const lastLine = tail.split("\n").at(-1) ?? "";
        const missing =
          (Option.isSome(exitCode) && Number(exitCode.value) === 127) ||
          /No such file|not found/i.test(tail);
        if (!(yield* Ref.get(connected)) && missing && entry.installable) {
          return yield* new AgentNeedsInstall({ message: lastLine });
        }
        return yield* new MachineAgentError({
          message:
            lastLine ||
            (Option.isNone(exitCode)
              ? "The machine stopped answering."
              : "The connection to the machine closed."),
        });
      }),
    );

  /** Keeps one machine connected, installing or upgrading its agent when asked to. */
  const connectLoop = Effect.fn("MachineAgents.connectLoop")(function* (entry: Entry) {
    let retryMs = MIN_RETRY_MS;
    let installedSinceOnline = false;
    while (true) {
      yield* setStatus(entry.id, "connecting");
      const connected = yield* Ref.make(false);
      const exit = yield* Effect.exit(attachOnce(entry, connected));
      if (yield* Ref.get(connected)) {
        retryMs = MIN_RETRY_MS;
        installedSinceOnline = false;
      }
      const failure = Option.getOrNull(Exit.findErrorOption(exit));
      if (failure?._tag === "AgentNeedsInstall" && !installedSinceOnline) {
        installedSinceOnline = true;
        yield* setStatus(entry.id, "installing");
        const installed = yield* Effect.exit(installer.install(entry.location));
        if (Exit.isSuccess(installed)) continue;
        const installError = Option.getOrNull(Exit.findErrorOption(installed));
        yield* setStatus(entry.id, "offline", installError?.message ?? null);
      } else {
        yield* setStatus(entry.id, "offline", failure?.message ?? null);
      }
      yield* Effect.sleep(retryMs);
      retryMs = Math.min(retryMs * 2, MAX_RETRY_MS);
    }
  });

  const describeLocal = Effect.fn("MachineAgents.describeLocal")(function* () {
    const entry: Entry = {
      id: LOCAL_MACHINE_CARD_ID,
      kind: "local",
      label: NodeOS.hostname(),
      location: { kind: "local" },
      watchedServices: [],
      installable: true,
    };
    if (binary.localTarget === null) {
      return { entry, unsupported: "The machine agent does not run on this system." };
    }
    const resolved = yield* Effect.option(binary.resolve(binary.localTarget));
    if (Option.isNone(resolved)) {
      return { entry, unsupported: "The machine agent is not built." };
    }
    // A dev checkout runs its build directly unless asked to install it like a release would.
    const installFromSource = yield* Config.Boolean("T3CODE_MACHINE_AGENT_INSTALL").pipe(
      Config.withDefault(false),
      Effect.orElseSucceed(() => false),
    );
    if (resolved.value.fromSource && !installFromSource) {
      return {
        entry: {
          ...entry,
          location: { kind: "local" as const, binaryPath: resolved.value.path },
          installable: false,
        },
        unsupported: null,
      };
    }
    return { entry, unsupported: null };
  });
  const local = yield* describeLocal();

  if (local.unsupported === null && local.entry.installable) {
    // Installed at start so the agent keeps an hour of history before anyone opens the page.
    yield* installer.ensure(local.entry.location).pipe(
      Effect.tapError((cause) =>
        Effect.logWarning("Could not install the local machine agent", { cause }),
      ),
      Effect.ignore,
      Effect.forkIn(layerScope),
    );
  } else if (local.unsupported !== null) {
    yield* Ref.set(
      cards,
      new Map([
        [
          LOCAL_MACHINE_CARD_ID,
          {
            card: { ...emptyCard(local.entry), status: "unsupported", error: local.unsupported },
            history: [],
            levels: CALM,
          },
        ],
      ]),
    );
  }

  const startSupervisor = Effect.gen(function* () {
    const connections = yield* FiberMap.make<string>();
    const running = new Map<string, Entry>();

    const start = Effect.fn("MachineAgents.start")(function* (entry: Entry) {
      running.set(entry.id, entry);
      yield* cardsLock.withPermits(1)(
        Effect.gen(function* () {
          const previous = (yield* Ref.get(cards)).get(entry.id);
          const state: CardState = {
            card: {
              ...(previous?.card ?? emptyCard(entry)),
              label: entry.label,
              status: "connecting",
            },
            history: previous?.history ?? [],
            levels: previous?.levels ?? CALM,
          };
          yield* Ref.update(cards, (map) => new Map(map).set(entry.id, state));
          yield* PubSub.publish(events, { type: "card", card: state.card });
        }),
      );
      yield* FiberMap.run(connections, entry.id, connectLoop(entry));
    });

    const reconcile = Effect.fn("MachineAgents.reconcile")(function* (
      hosts: ReadonlyArray<MachineHostConfig>,
    ) {
      const wanted = new Map(hosts.map((host) => [host.id, sshEntry(host)]));
      for (const [id, entry] of running) {
        const next = wanted.get(id);
        if (entry.kind === "local" || (next !== undefined && sameEntry(entry, next))) continue;
        running.delete(id);
        yield* FiberMap.remove(connections, id);
        if (next === undefined) {
          yield* cardsLock.withPermits(1)(
            Effect.gen(function* () {
              yield* Ref.update(cards, (map) => {
                const updated = new Map(map);
                updated.delete(id);
                return updated;
              });
              yield* PubSub.publish(events, { type: "removed", id });
            }),
          );
        }
      }
      for (const entry of wanted.values()) {
        if (!running.has(entry.id)) yield* start(entry);
      }
    });

    if (local.unsupported === null) yield* start(local.entry);
    const changes = yield* settings.subscribeChanges;
    yield* reconcile(
      yield* settings.getSettings.pipe(
        Effect.map((value) => value.machineHosts),
        Effect.orElseSucceed(() => []),
      ),
    );
    yield* changes.pipe(
      Stream.runForEach((value) => reconcile(value.machineHosts)),
      Effect.forkScoped,
    );
    // Cards outlive their connections; mark them offline so a later snapshot does not look live.
    yield* Effect.addFinalizer(() =>
      Effect.forEach([...running.keys()], (id) => setStatus(id, "offline"), { discard: true }),
    );
  });

  const lifecycleLock = yield* Semaphore.make(1);
  const listeners = yield* Ref.make(0);
  const supervisor = yield* Ref.make<Scope.Closeable | null>(null);
  const linger = yield* FiberHandle.make();

  const stopSupervisor = lifecycleLock.withPermits(1)(
    Effect.gen(function* () {
      const scope = yield* Ref.get(supervisor);
      if ((yield* Ref.get(listeners)) > 0 || scope === null) return;
      yield* Ref.set(supervisor, null);
      yield* Scope.close(scope, Exit.void);
    }),
  );

  const retain = lifecycleLock.withPermits(1)(
    Effect.gen(function* () {
      yield* Ref.update(listeners, (count) => count + 1);
      yield* FiberHandle.clear(linger);
      if ((yield* Ref.get(supervisor)) !== null) return;
      const scope = yield* Scope.fork(layerScope);
      yield* Ref.set(supervisor, scope);
      yield* startSupervisor.pipe(Scope.provide(scope));
    }),
  );

  const release = lifecycleLock.withPermits(1)(
    Effect.gen(function* () {
      const remaining = yield* Ref.updateAndGet(listeners, (count) => count - 1);
      if (remaining === 0) {
        yield* FiberHandle.run(linger, Effect.delay(stopSupervisor, IDLE_LINGER));
      }
    }),
  );

  const snapshot = Ref.get(cards).pipe(
    Effect.map((map): MachinesStreamEvent => {
      const states = [...map.values()];
      return {
        type: "cards",
        cards: states.map((state) => state.card),
        history: Object.fromEntries(states.map((state) => [state.card.id, state.history])),
      };
    }),
  );

  const stream = Stream.unwrap(
    Effect.gen(function* () {
      yield* Effect.acquireRelease(retain, () => release);
      const subscription = yield* subscribeBeforeSnapshot(events, snapshot, cardsLock);
      return Stream.concat(Stream.make(subscription.latest), subscription.changes);
    }),
  );

  const request = Effect.fn("MachineAgents.request")(function* (
    id: string,
    build: (requestId: string) => AgentCommand,
  ) {
    const link = (yield* Ref.get(links)).get(id);
    if (link === undefined) {
      return yield* new MachineAgentError({ message: "That machine is not connected." });
    }
    const requestId = yield* nextRequestId("request");
    const deferred = yield* Deferred.make<void, MachineAgentError>();
    yield* Ref.update(pending, (map) => new Map(map).set(requestId, deferred));
    yield* link.send(build(requestId)).pipe(
      Effect.andThen(Deferred.await(deferred)),
      Effect.timeoutOrElse({
        duration: REQUEST_TIMEOUT,
        orElse: () =>
          Effect.fail(new MachineAgentError({ message: "The machine did not answer in time." })),
      }),
      Effect.ensuring(
        Ref.update(pending, (map) => {
          const next = new Map(map);
          next.delete(requestId);
          return next;
        }),
      ),
    );
  });

  const settingsError = (cause: { readonly message: string }) =>
    new MachineAgentError({ message: cause.message });

  const add = Effect.fn("MachineAgents.add")(function* (input: MachinesAddInput) {
    const current = yield* settings.getSettings.pipe(Effect.mapError(settingsError));
    const existing = current.machineHosts.find((host) => host.target === input.target);
    if (existing !== undefined) return existing;
    yield* installer.install({ kind: "ssh", target: sshTargetFromString(input.target) });
    const label = input.label ?? input.target.slice(input.target.lastIndexOf("@") + 1);
    // Re-read after the install so a host added meanwhile is kept.
    const latest = yield* settings.getSettings.pipe(Effect.mapError(settingsError));
    const host: MachineHostConfig = {
      id: machineHostId(
        label,
        new Set([LOCAL_MACHINE_CARD_ID, ...latest.machineHosts.map((entry) => entry.id)]),
      ),
      label,
      target: input.target,
    };
    yield* settings
      .updateSettings({ machineHosts: [...latest.machineHosts, host] })
      .pipe(Effect.mapError(settingsError));
    return host;
  });

  const remove = Effect.fn("MachineAgents.remove")(function* (id: string) {
    const current = yield* settings.getSettings.pipe(Effect.mapError(settingsError));
    const host = current.machineHosts.find((entry) => entry.id === id);
    if (host === undefined) return;
    yield* installer.uninstall({ kind: "ssh", target: sshTargetFromString(host.target) }).pipe(
      Effect.tapError((cause) =>
        Effect.logWarning("Could not uninstall the machine agent", { machine: id, cause }),
      ),
      Effect.ignore,
    );
    const latest = yield* settings.getSettings.pipe(Effect.mapError(settingsError));
    yield* settings
      .updateSettings({ machineHosts: latest.machineHosts.filter((entry) => entry.id !== id) })
      .pipe(Effect.mapError(settingsError));
  });

  return MachineAgents.of({
    stream,
    add,
    remove,
    refresh: Effect.fn("MachineAgents.refresh")(function* (id, what) {
      yield* request(id, (requestId) => ({ type: "refresh", requestId, what }));
    }),
    action: Effect.fn("MachineAgents.action")(function* (id, action) {
      yield* request(id, (requestId) => ({ ...action, requestId }));
    }),
  });
});

const sameEntry = (left: Entry, right: Entry) =>
  left.label === right.label &&
  JSON.stringify(left.location) === JSON.stringify(right.location) &&
  left.watchedServices.join("\n") === right.watchedServices.join("\n");

export const layer = Layer.effect(MachineAgents, make);
