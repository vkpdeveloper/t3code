import * as Schema from "effect/Schema";

import {
  EnvironmentId,
  NonNegativeInt,
  PositiveInt,
  ThreadId,
  TrimmedNonEmptyString,
} from "./baseSchemas.ts";
import { MachineHostConfig, MachineHostId } from "./machineHosts.ts";
import { HostDiskSnapshot, HostPressure } from "./resourceTelemetry.ts";

/**
 * `t3-machine-agent` (native/machine-agent) speaks NDJSON over `attach`. These schemas mirror its
 * `protocol.rs`; every line from an agent is decoded with them. Unknown fields are ignored.
 */
export const MACHINE_AGENT_PROTOCOL_VERSION = 1 as const;
/** The bundled agent's version, the `version` in native/machine-agent/Cargo.toml. */
export const MACHINE_AGENT_VERSION = "0.1.0";

const Version = Schema.Literal(MACHINE_AGENT_PROTOCOL_VERSION);
const Percent = Schema.Number;

export const MachineAgentCapabilities = Schema.Struct({
  cpuPressure: Schema.Boolean,
  memoryPressure: Schema.Boolean,
  ioPressure: Schema.Boolean,
  temperature: Schema.Boolean,
  fans: Schema.Boolean,
  thermalThrottle: Schema.Boolean,
  battery: Schema.Boolean,
  services: Schema.Boolean,
  containers: Schema.Boolean,
  pendingUpdates: Schema.Boolean,
});
export type MachineAgentCapabilities = typeof MachineAgentCapabilities.Type;

export const MachineAgentHello = Schema.Struct({
  v: Version,
  type: Schema.Literal("hello"),
  agentVersion: TrimmedNonEmptyString,
  protocolVersion: PositiveInt,
  /** Rust's `std::env::consts::OS`, such as `linux` or `macos`. */
  os: TrimmedNonEmptyString,
  osName: Schema.NullOr(TrimmedNonEmptyString),
  kernel: Schema.NullOr(Schema.String),
  arch: TrimmedNonEmptyString,
  hostname: Schema.NullOr(Schema.String),
  capabilities: MachineAgentCapabilities,
});
export type MachineAgentHello = typeof MachineAgentHello.Type;

export const MachineProcessIdentity = Schema.Struct({
  pid: PositiveInt,
  startTimeMs: NonNegativeInt,
});
export type MachineProcessIdentity = typeof MachineProcessIdentity.Type;

/** Processes grouped by name; never command lines. */
export const MachineProcessGroup = Schema.Struct({
  name: Schema.String,
  count: PositiveInt,
  /** Averaged over the last 10 s. */
  cpuCores: Schema.Number,
  memoryBytes: NonNegativeInt,
  processes: Schema.Array(MachineProcessIdentity),
});
export type MachineProcessGroup = typeof MachineProcessGroup.Type;

export const MachineBattery = Schema.Struct({
  percent: NonNegativeInt,
  charging: Schema.Boolean,
  onPower: Schema.Boolean,
  healthPercent: Schema.NullOr(NonNegativeInt),
  chargeLimitPercent: Schema.NullOr(NonNegativeInt),
});
export type MachineBattery = typeof MachineBattery.Type;

const MachineAgentSnapshotFields = {
  sampledAt: NonNegativeInt,
  uptimeSeconds: NonNegativeInt,
  cpu: Schema.Struct({
    count: PositiveInt,
    /** Share of all cores busy, 0 to 1. */
    utilization: Schema.NullOr(Schema.Number),
    utilization1m: Schema.NullOr(Schema.Number),
    loadAverage: Schema.NullOr(Schema.Tuple([Schema.Number, Schema.Number, Schema.Number])),
    /** Linux PSI, in percent. */
    pressureSome60: Schema.NullOr(Percent),
  }),
  memory: Schema.Struct({
    totalBytes: NonNegativeInt,
    availableBytes: NonNegativeInt,
    swapTotalBytes: NonNegativeInt,
    swapUsedBytes: NonNegativeInt,
    zramUsedBytes: Schema.NullOr(NonNegativeInt),
    pressureSome10: Schema.NullOr(Percent),
    pressureFull10: Schema.NullOr(Percent),
    /** macOS `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical. */
    darwinPressureLevel: Schema.NullOr(PositiveInt),
  }),
  ioPressureFull60: Schema.NullOr(Percent),
  disks: Schema.Array(HostDiskSnapshot),
  cpuTemperatureCelsius: Schema.NullOr(Schema.Number),
  fansRpm: Schema.NullOr(Schema.Array(NonNegativeInt)),
  /** Heat slowed the CPU during the last interval. */
  thermalThrottled: Schema.NullOr(Schema.Boolean),
  battery: Schema.NullOr(MachineBattery),
  topByCpu: Schema.Array(MachineProcessGroup),
  topByMemory: Schema.Array(MachineProcessGroup),
};

export const MachineAgentSnapshot = Schema.Struct({
  v: Version,
  type: Schema.Literal("snapshot"),
  ...MachineAgentSnapshotFields,
});
export type MachineAgentSnapshot = typeof MachineAgentSnapshot.Type;

/** A snapshot as clients see it, without the envelope. */
export const MachineSnapshot = Schema.Struct(MachineAgentSnapshotFields);
export type MachineSnapshot = typeof MachineSnapshot.Type;

export const MachineHistoryPoint = Schema.Struct({
  sampledAt: NonNegativeInt,
  cpuUtilization: Schema.NullOr(Schema.Number),
  memoryUsedBytes: NonNegativeInt,
});
export type MachineHistoryPoint = typeof MachineHistoryPoint.Type;

export const MachineAgentHistory = Schema.Struct({
  v: Version,
  type: Schema.Literal("history"),
  requestId: TrimmedNonEmptyString,
  points: Schema.Array(MachineHistoryPoint),
});
export type MachineAgentHistory = typeof MachineAgentHistory.Type;

export const MachineServiceState = Schema.Struct({
  unit: TrimmedNonEmptyString,
  scope: Schema.Literals(["user", "system"]),
  state: Schema.String,
});

export const MachineWorktree = Schema.Struct({
  path: TrimmedNonEmptyString,
  totalBytes: NonNegativeInt,
  /** Bytes in files with a single link: what deleting it frees. */
  uniqueBytes: NonNegativeInt,
  modifiedAt: NonNegativeInt,
});
export type MachineWorktree = typeof MachineWorktree.Type;

export const MachineCache = Schema.Struct({
  kind: Schema.Literals(["cargo-target", "bun", "pnpm", "npm", "cargo-registry", "playwright"]),
  path: TrimmedNonEmptyString,
  bytes: NonNegativeInt,
});
export type MachineCache = typeof MachineCache.Type;

export const MachineDevServer = Schema.Struct({
  name: TrimmedNonEmptyString,
  url: TrimmedNonEmptyString,
});

const MachineAgentSlowFields = {
  services: Schema.NullOr(
    Schema.Struct({
      failedUnits: Schema.Array(TrimmedNonEmptyString),
      watched: Schema.Array(MachineServiceState),
    }),
  ),
  containers: Schema.NullOr(
    Schema.Array(Schema.Struct({ name: TrimmedNonEmptyString, state: Schema.String })),
  ),
  devServers: Schema.NullOr(Schema.Array(MachineDevServer)),
  pendingUpdates: Schema.NullOr(NonNegativeInt),
  worktrees: Schema.NullOr(Schema.Array(MachineWorktree)),
  caches: Schema.NullOr(Schema.Array(MachineCache)),
  worktreesScannedAt: Schema.NullOr(NonNegativeInt),
};

export const MachineAgentSlow = Schema.Struct({
  v: Version,
  type: Schema.Literal("slow"),
  ...MachineAgentSlowFields,
});
export type MachineAgentSlow = typeof MachineAgentSlow.Type;

export const MachineSlow = Schema.Struct(MachineAgentSlowFields);
export type MachineSlow = typeof MachineSlow.Type;

export const MachineAgentDone = Schema.Struct({
  v: Version,
  type: Schema.Literal("done"),
  requestId: TrimmedNonEmptyString,
});

export const MachineAgentErrorMessage = Schema.Struct({
  v: Version,
  type: Schema.Literal("error"),
  requestId: Schema.NullOr(TrimmedNonEmptyString),
  message: Schema.String,
});

export const MachineAgentMessage = Schema.Union([
  MachineAgentHello,
  MachineAgentSnapshot,
  MachineAgentHistory,
  MachineAgentSlow,
  MachineAgentDone,
  MachineAgentErrorMessage,
]);
export type MachineAgentMessage = typeof MachineAgentMessage.Type;

/** What `t3-machine-agent install` prints. */
export const MachineAgentInstallReport = Schema.Struct({
  service: Schema.Literals(["systemd", "launchd", "none"]),
  linger: Schema.NullOr(Schema.Boolean),
});
export type MachineAgentInstallReport = typeof MachineAgentInstallReport.Type;

export const MachineAction = Schema.Union([
  Schema.Struct({
    type: Schema.Literal("killProcess"),
    pid: PositiveInt,
    startTimeMs: NonNegativeInt,
  }),
  Schema.Struct({ type: Schema.Literal("deleteWorktree"), path: TrimmedNonEmptyString }),
  Schema.Struct({ type: Schema.Literal("cleanTarget"), path: TrimmedNonEmptyString }),
  Schema.Struct({ type: Schema.Literal("restartService"), unit: TrimmedNonEmptyString }),
]);
export type MachineAction = typeof MachineAction.Type;

export const MachineRefreshKind = Schema.Literals(["worktrees", "updates"]);
export type MachineRefreshKind = typeof MachineRefreshKind.Type;

/** The card id of the machine the server runs on. */
export const LOCAL_MACHINE_CARD_ID = "local";

export const MachineCardStatus = Schema.Literals([
  "connecting",
  "installing",
  "online",
  "offline",
  "unsupported",
]);
export type MachineCardStatus = typeof MachineCardStatus.Type;

export const MachineCard = Schema.Struct({
  /** `local`, or the SSH host's id. */
  id: TrimmedNonEmptyString,
  kind: Schema.Literals(["local", "ssh"]),
  label: TrimmedNonEmptyString,
  /** The machine's own hostname, which tells the same machine apart across servers. Absent from older servers. */
  hostname: Schema.optionalKey(Schema.NullOr(Schema.String)),
  status: MachineCardStatus,
  /** Why the card is offline or unsupported. */
  error: Schema.NullOr(Schema.String),
  agentVersion: Schema.NullOr(TrimmedNonEmptyString),
  osName: Schema.NullOr(TrimmedNonEmptyString),
  kernel: Schema.NullOr(Schema.String),
  /** The T3 server's own version, on the local card. */
  t3Version: Schema.NullOr(TrimmedNonEmptyString),
  snapshot: Schema.NullOr(MachineSnapshot),
  slow: Schema.NullOr(MachineSlow),
  pressure: Schema.NullOr(HostPressure),
  /** Agent processes in the top lists, by pid, on a machine whose server runs them. */
  threads: Schema.Array(Schema.Struct({ pid: PositiveInt, threadId: ThreadId })),
  /** Round trip to the agent over its connection. */
  latencyMs: Schema.NullOr(NonNegativeInt),
  /** How Tailscale reaches it: null when not over Tailscale. */
  tailscale: Schema.NullOr(
    Schema.Struct({ direct: Schema.Boolean, relay: Schema.NullOr(Schema.String) }),
  ),
});
export type MachineCard = typeof MachineCard.Type;

export const MachinesStreamEvent = Schema.Union([
  Schema.Struct({
    type: Schema.Literal("cards"),
    cards: Schema.Array(MachineCard),
    /** The last hour per card id, one point per 30 s. */
    history: Schema.Record(Schema.String, Schema.Array(MachineHistoryPoint)),
  }),
  Schema.Struct({
    type: Schema.Literal("card"),
    card: MachineCard,
    /** Replaces the card's history, after the agent (re)connects. */
    history: Schema.optionalKey(Schema.Array(MachineHistoryPoint)),
  }),
  /** A new sample, so the rest of the card is not resent every few seconds. */
  Schema.Struct({
    type: Schema.Literal("sample"),
    id: TrimmedNonEmptyString,
    snapshot: MachineSnapshot,
    pressure: HostPressure,
    latencyMs: Schema.NullOr(NonNegativeInt),
    /** Appended to the history at most every 30 s. */
    point: Schema.NullOr(MachineHistoryPoint),
  }),
  Schema.Struct({ type: Schema.Literal("removed"), id: TrimmedNonEmptyString }),
]);
export type MachinesStreamEvent = typeof MachinesStreamEvent.Type;

/**
 * Machines of the environments this server is linked to, relayed read-only so a client sees them
 * without its own connection to each. A server relays only its links' own cards, never theirs.
 */
export const LinkedMachinesStreamEvent = Schema.Union([
  /** Every link relayed, replacing the last list. */
  Schema.Struct({
    type: Schema.Literal("links"),
    links: Schema.Array(
      Schema.Struct({ environmentId: EnvironmentId, label: TrimmedNonEmptyString }),
    ),
  }),
  Schema.Struct({
    type: Schema.Literal("machines"),
    environmentId: EnvironmentId,
    event: MachinesStreamEvent,
  }),
  /** The link stopped answering; its last cards no longer hold. */
  Schema.Struct({
    type: Schema.Literal("unreachable"),
    environmentId: EnvironmentId,
    message: Schema.String,
  }),
]);
export type LinkedMachinesStreamEvent = typeof LinkedMachinesStreamEvent.Type;

export const MachinesAddInput = Schema.Struct({
  target: MachineHostConfig.fields.target,
  label: Schema.optionalKey(TrimmedNonEmptyString),
});
export type MachinesAddInput = typeof MachinesAddInput.Type;

export const MachinesRemoveInput = Schema.Struct({ id: MachineHostId });
export const MachinesRefreshInput = Schema.Struct({
  id: TrimmedNonEmptyString,
  what: MachineRefreshKind,
});
export const MachinesActionInput = Schema.Struct({
  id: TrimmedNonEmptyString,
  action: MachineAction,
});
export type MachinesActionInput = typeof MachinesActionInput.Type;

export class MachineAgentError extends Schema.TaggedError<MachineAgentError>()(
  "MachineAgentError",
  { message: Schema.String },
) {}
