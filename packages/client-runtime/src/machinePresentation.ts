import type {
  MachineAction,
  MachineCache,
  MachineProcessGroup,
  MachineSlow,
  MachineSnapshot,
  MachineWorktree,
} from "@t3tools/contracts/machineAgent";
import type {
  HostDiskSnapshot,
  HostPressure,
  HostPressureLevel,
} from "@t3tools/contracts/resourceTelemetry";
import { formatBytes, formatDecimal } from "@t3tools/shared/formatBytes";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { msg, part, plural, type M } from "gt-i18n";
import {
  connectionErrorText,
  type EnvironmentConnectionPresentation,
} from "./connection/presentation.ts";
import { markedTextEnglish } from "./errors/translatable.ts";
import type { MachineEntry } from "./state/machines.ts";

/** Critical: work is failing or about to stop. Warning: work is slowed, or soon will be. */
export type MachineProblemLevel = "warning" | "critical";

/** What uses the most of a resource, once it uses enough of it to matter. */
export interface MachineCulprit {
  readonly name: string;
  /** Cores or bytes. */
  readonly amount: number;
  /** It alone uses at least half of what is in use. */
  readonly mostly: boolean;
}

export interface MachineServiceProblem {
  readonly unit: string;
  readonly failed: boolean;
  /** The machine agent restarts only the user services it was told to watch. */
  readonly restartable: boolean;
}

export type MachineProblem = { readonly level: MachineProblemLevel } & (
  | {
      readonly kind: "cpu";
      readonly fraction: number | null;
      readonly cores: number;
      readonly culprit: MachineCulprit | null;
    }
  | {
      readonly kind: "memory";
      readonly availableBytes: number;
      readonly totalBytes: number;
      readonly culprit: MachineCulprit | null;
    }
  | { readonly kind: "swap"; readonly usedBytes: number; readonly totalBytes: number }
  | { readonly kind: "io"; readonly stalledPercent: number | null }
  | {
      readonly kind: "disk";
      readonly mount: string;
      readonly name: string;
      readonly freeBytes: number;
      readonly totalBytes: number;
    }
  | { readonly kind: "heat"; readonly celsius: number | null; readonly throttled: boolean }
  | { readonly kind: "battery"; readonly percent: number }
  | { readonly kind: "services"; readonly services: ReadonlyArray<MachineServiceProblem> }
  | { readonly kind: "containers"; readonly names: ReadonlyArray<string> }
);
export type MachineProblemKind = MachineProblem["kind"];

/** Why a machine shows no live numbers. */
export interface MachineSilence {
  readonly kind: "offline" | "connecting" | "installing" | "unsupported" | "waiting" | "noData";
  readonly reason: Pick<EnvironmentConnectionPresentation, "error" | "i18nError"> | null;
}

export type MachineHealthLevel =
  | MachineProblemLevel
  | "good"
  | "offline"
  | "connecting"
  | "unknown";

export interface MachineHealth {
  readonly level: MachineHealthLevel;
  /** Worst first. */
  readonly problems: ReadonlyArray<MachineProblem>;
  readonly silence: MachineSilence | null;
  /** When readings that carry no average of their own went high, on the machine's clock. */
  readonly highSince: {
    readonly sampledAt: number;
    readonly cpu: number | null;
    readonly heat: number | null;
  } | null;
}

/** How this client reaches an environment, and what its server says about the same machine. */
export interface MachineEnvironmentState {
  readonly connection: EnvironmentConnectionPresentation;
  readonly hostPressure: HostPressure | undefined;
}

const GIB = 1024 ** 3;
const MINUTE = 60_000;

// Each pair is where a problem starts and where it ends, so a reading that hovers near a limit
// does not switch the verdict back and forth.
/** Nine tenths busy for a minute leaves no room for more work, even before anything waits. */
const BUSY_CPU = { start: 0.9, end: 0.8 };
/** Linux ends programs soon after available memory falls this low. macOS reports its own level. */
const SHORT_MEMORY = { start: 0.05, end: 0.08 };
/** Full swap only matters while memory is short too; idle pages parked in it are normal. */
const FULL_SWAP = { start: 0.9, end: 0.8 };
const SHORT_MEMORY_FOR_SWAP = { start: 0.15, end: 0.2 };
/** The server's disk limits (`diskLevel` in HostResources.ts), here for every volume. */
const LOW_DISK = {
  critical: (total: number) => Math.min(5 * GIB, total * 0.05),
  warning: (total: number) => Math.min(20 * GIB, total * 0.15),
  end: 1.25,
};
/** Most CPUs slow themselves down from about 95 °C. */
const HOT_CELSIUS = { start: 90, end: 80 };
/** A laptop's short burst also reads 90 °C. */
const HOT_FOR = 30_000;
const LOW_BATTERY = { critical: 10, warning: 20 };
/** macOS lists mounted disk images, which are always full, next to real drives. */
const DISK_IMAGE_LIMIT = 16 * GIB;
/** A program below a fifth of what is in use does not explain the problem. */
const CULPRIT_SHARE = 0.2;

/** Failures that end work first, then what slows it. */
const KIND_ORDER: ReadonlyArray<MachineProblemKind> = [
  "disk",
  "memory",
  "cpu",
  "io",
  "battery",
  "heat",
  "swap",
  "services",
  "containers",
];

const LEVEL_RANK = { none: 0, elevated: 1, severe: 2 } as const;

function serverLevel(
  ...levels: ReadonlyArray<HostPressureLevel | undefined>
): MachineProblemLevel | null {
  const worst = Math.max(...levels.map((level) => LEVEL_RANK[level ?? "none"]));
  return worst === 2 ? "critical" : worst === 1 ? "warning" : null;
}

/** The live sample, while the machine answers and its agent reports. */
export function machineSnapshot(entry: MachineEntry): MachineSnapshot | null {
  return entry.reachable && entry.card?.status === "online" ? entry.card.snapshot : null;
}

const clampFraction = (fraction: number) => Math.max(0, Math.min(1, fraction));

/** `512 GB` and `2 TB`: disk and memory sizes are mostly round, so a trailing zero says nothing. */
export function machineBytes(bytes: number, locale?: string): string {
  const terabytes = bytes / 1024 ** 4;
  const text =
    terabytes < 1 ? formatBytes(bytes, locale) : `${formatDecimal(terabytes, 1, locale)} TB`;
  return text.replace(/[.,]0 /, " ");
}

export const percentOf = (fraction: number) => Math.round(clampFraction(fraction) * 100);

/** The one-minute average, which a glance reads better than the latest few seconds. */
export function cpuFraction(snapshot: MachineSnapshot): number | null {
  return snapshot.cpu.utilization1m ?? snapshot.cpu.utilization;
}

export function memoryUsedBytes(snapshot: MachineSnapshot): number {
  return Math.max(0, snapshot.memory.totalBytes - snapshot.memory.availableBytes);
}

export function memoryFraction(snapshot: MachineSnapshot): number | null {
  return snapshot.memory.totalBytes > 0
    ? memoryUsedBytes(snapshot) / snapshot.memory.totalBytes
    : null;
}

function culpritOf(
  groups: ReadonlyArray<MachineProcessGroup>,
  amountOf: (group: MachineProcessGroup) => number,
  used: number,
): MachineCulprit | null {
  const top = groups[0];
  if (top === undefined || used <= 0) return null;
  const amount = amountOf(top);
  return amount < used * CULPRIT_SHARE
    ? null
    : { name: top.name, amount, mostly: amount >= used / 2 };
}

const isRealVolume = (disk: HostDiskSnapshot) =>
  disk.totalBytes > 0 &&
  (disk.isT3Storage === true ||
    !disk.mount.startsWith("/Volumes/") ||
    disk.totalBytes >= DISK_IMAGE_LIMIT);

function diskProblem(
  disk: HostDiskSnapshot,
  held: MachineProblemLevel | null,
  reported: MachineProblemLevel | null,
): MachineProblem | null {
  const below = (limit: number, holds: boolean) =>
    disk.freeBytes < (holds ? limit * LOW_DISK.end : limit);
  const level =
    reported === "critical" || below(LOW_DISK.critical(disk.totalBytes), held === "critical")
      ? "critical"
      : reported === "warning" || below(LOW_DISK.warning(disk.totalBytes), held !== null)
        ? "warning"
        : null;
  return level === null
    ? null
    : {
        kind: "disk",
        level,
        mount: disk.mount,
        name: disk.label ?? disk.mount,
        freeBytes: disk.freeBytes,
        totalBytes: disk.totalBytes,
      };
}

function serviceProblems(services: MachineSlow["services"]): ReadonlyArray<MachineServiceProblem> {
  if (services === null) return [];
  const watched = services.watched.filter(
    (service) => service.state === "failed" || service.state === "inactive",
  );
  return [
    ...watched.map((service) => ({
      unit: service.unit,
      failed: service.state === "failed",
      restartable: service.scope === "user",
    })),
    ...services.failedUnits
      .filter((unit) => !watched.some((service) => service.unit === unit))
      .map((unit) => ({ unit, failed: true, restartable: false })),
  ];
}

function findProblems(
  entry: MachineEntry,
  snapshot: MachineSnapshot,
  previous: MachineHealth | null,
  hostPressure: HostPressure | undefined,
): Pick<MachineHealth, "problems" | "highSince"> {
  const pressure = entry.card?.pressure;
  const slow = entry.card?.slow ?? null;
  const { memory, battery } = snapshot;
  const now = snapshot.sampledAt;
  const problems: MachineProblem[] = [];
  const holds = (kind: MachineProblemKind) =>
    previous?.problems.some((problem) => problem.kind === kind) === true;
  // A gap in the samples proves nothing about the time in between.
  const since =
    previous?.highSince != null && now - previous.highSince.sampledAt <= MINUTE
      ? previous.highSince
      : null;

  const cpu = cpuFraction(snapshot);
  const cpuHigh = cpu !== null && cpu >= (holds("cpu") ? BUSY_CPU.end : BUSY_CPU.start);
  const cpuSince = cpuHigh ? (since?.cpu ?? now) : null;
  // Without the agent's one-minute average, a single high reading has to last a minute first.
  const cpuBusy =
    cpuSince !== null &&
    (snapshot.cpu.utilization1m !== null || holds("cpu") || now - cpuSince >= MINUTE);
  const cpuLevel = serverLevel(pressure?.cpu, hostPressure?.cpu) ?? (cpuBusy ? "warning" : null);
  if (cpuLevel !== null) {
    const cores = snapshot.cpu.count;
    problems.push({
      kind: "cpu",
      level: cpuLevel,
      fraction: cpu,
      cores,
      culprit: culpritOf(snapshot.topByCpu, (group) => group.cpuCores, (cpu ?? 1) * cores),
    });
  }

  const available = memory.totalBytes > 0 ? memory.availableBytes / memory.totalBytes : 1;
  const isMac = memory.darwinPressureLevel !== null || entry.card?.osName?.startsWith("macOS");
  const memoryShort =
    !isMac && available < (holds("memory") ? SHORT_MEMORY.end : SHORT_MEMORY.start);
  const memoryLevel =
    serverLevel(pressure?.memory, hostPressure?.memory) ?? (memoryShort ? "warning" : null);
  if (memoryLevel !== null) {
    problems.push({
      kind: "memory",
      level: memoryLevel,
      availableBytes: memory.availableBytes,
      totalBytes: memory.totalBytes,
      culprit: culpritOf(
        snapshot.topByMemory,
        (group) => group.memoryBytes,
        memoryUsedBytes(snapshot),
      ),
    });
  }

  const swapEdge = holds("swap") ? "end" : "start";
  if (
    !isMac &&
    memory.swapTotalBytes > 0 &&
    memory.swapUsedBytes / memory.swapTotalBytes >= FULL_SWAP[swapEdge] &&
    available < SHORT_MEMORY_FOR_SWAP[swapEdge]
  ) {
    problems.push({
      kind: "swap",
      level: "warning",
      usedBytes: memory.swapUsedBytes,
      totalBytes: memory.swapTotalBytes,
    });
  }

  const ioLevel = serverLevel(pressure?.io, hostPressure?.io);
  if (ioLevel !== null) {
    problems.push({ kind: "io", level: ioLevel, stalledPercent: snapshot.ioPressureFull60 });
  }

  const disks = snapshot.disks.filter(isRealVolume);
  // The server's own disk pressure is about the volume that holds T3 Code's data. Where no volume
  // is marked as that one, the pressure can only be about the fullest.
  const t3Disk =
    disks.find((disk) => disk.isT3Storage) ??
    [...disks].sort((left, right) => left.freeBytes - right.freeBytes)[0];
  for (const disk of disks) {
    const held = previous?.problems.find(
      (problem) => problem.kind === "disk" && problem.mount === disk.mount,
    );
    const problem = diskProblem(
      disk,
      held?.level ?? null,
      disk === t3Disk ? serverLevel(hostPressure?.disk) : null,
    );
    if (problem !== null) problems.push(problem);
  }

  const celsius = snapshot.cpuTemperatureCelsius;
  const throttled = snapshot.thermalThrottled === true;
  const hot =
    throttled ||
    (celsius !== null && celsius >= (holds("heat") ? HOT_CELSIUS.end : HOT_CELSIUS.start));
  const heatSince = hot ? (since?.heat ?? now) : null;
  // Heat slows the CPU and does not stop it, so it is never critical.
  if (heatSince !== null && (holds("heat") || now - heatSince >= HOT_FOR)) {
    problems.push({ kind: "heat", level: "warning", celsius, throttled });
  }

  if (battery !== null && !battery.onPower && battery.percent <= LOW_BATTERY.warning) {
    problems.push({
      kind: "battery",
      level: battery.percent <= LOW_BATTERY.critical ? "critical" : "warning",
      percent: battery.percent,
    });
  }

  const services = serviceProblems(slow?.services ?? null);
  if (services.length > 0) problems.push({ kind: "services", level: "warning", services });

  // A stopped container is often a finished job, and the agent sends no exit code to tell. One
  // that Docker keeps restarting is broken.
  const restarting = (slow?.containers ?? []).filter(
    (container) => container.state === "restarting",
  );
  if (restarting.length > 0) {
    problems.push({
      kind: "containers",
      level: "warning",
      names: restarting.map((container) => container.name),
    });
  }

  return {
    problems: [...problems].sort(
      (left, right) =>
        Number(right.level === "critical") - Number(left.level === "critical") ||
        KIND_ORDER.indexOf(left.kind) - KIND_ORDER.indexOf(right.kind),
    ),
    highSince: { sampledAt: now, cpu: cpuSince, heat: heatSince },
  };
}

function silenceOf(
  entry: MachineEntry,
  environment: MachineEnvironmentState | null,
): MachineSilence {
  if (!entry.reachable) {
    if (entry.lostServer !== null) {
      const text = [msg`Reached through ${{ name: entry.lostServer }}, which is not connected`];
      return { kind: "offline", reason: { error: markedTextEnglish(text), i18nError: text } };
    }
    if (environment === null) {
      // A link that has said nothing yet is still being tried.
      return entry.error === null
        ? { kind: "connecting", reason: null }
        : { kind: "offline", reason: { error: entry.error } };
    }
    const { connection } = environment;
    const trying =
      connection.phase === "connecting" ||
      // Back, but the server has not sent its machines again.
      connection.phase === "connected" ||
      connection.awaitingApproval === true ||
      (connection.phase === "reconnecting" && connection.error === null);
    return {
      kind: trying ? "connecting" : "offline",
      reason: connection.error === null ? null : connection,
    };
  }
  const status = entry.card?.status;
  // An environment that answers is online even when nothing on it measures the machine.
  if (entry.kind === "environment") {
    return {
      kind: status === "installing" || status === "connecting" ? "waiting" : "noData",
      reason: null,
    };
  }
  return {
    kind: status === undefined || status === "online" ? "waiting" : status,
    reason: entry.card?.error == null ? null : { error: entry.card.error },
  };
}

const SILENCE_LEVEL = {
  offline: "offline",
  connecting: "connecting",
  installing: "connecting",
  unsupported: "unknown",
  waiting: "unknown",
  noData: "unknown",
} as const satisfies Record<MachineSilence["kind"], MachineHealthLevel>;

/**
 * The verdict on one machine. Every place that judges a machine reads this one. `previous` is the
 * last verdict on the same machine: it keeps a reading that hovers near a limit from flickering.
 * `environment` is null for a machine this client reaches through a server.
 */
export function machineHealth(
  entry: MachineEntry,
  previous: MachineHealth | null = null,
  environment: MachineEnvironmentState | null = null,
): MachineHealth {
  const snapshot = machineSnapshot(entry);
  if (snapshot === null) {
    const silence = silenceOf(entry, environment);
    // The server keeps retrying a machine that is gone, so its card alternates between offline and
    // connecting. It stays offline, with the reason, until it answers.
    if (silence.kind === "connecting" && silence.reason === null && previous?.level === "offline") {
      return previous;
    }
    return { level: SILENCE_LEVEL[silence.kind], problems: [], silence, highSince: null };
  }
  const found = findProblems(entry, snapshot, previous, environment?.hostPressure);
  return { ...found, level: found.problems[0]?.level ?? "good", silence: null };
}

/** The level of the problems of these kinds, to highlight a number where it is shown. */
export function machineProblemLevel(
  health: MachineHealth,
  ...kinds: ReadonlyArray<MachineProblemKind>
): MachineProblemLevel | null {
  return health.problems.find((problem) => kinds.includes(problem.kind))?.level ?? null;
}

export function machineDiskLevel(health: MachineHealth, mount: string): MachineProblemLevel | null {
  return (
    health.problems.find((problem) => problem.kind === "disk" && problem.mount === mount)?.level ??
    null
  );
}

export interface MachineVital {
  readonly percent: number | null;
  readonly level: MachineProblemLevel | null;
}

/** CPU, memory and disk in percent, to compare machines at a glance; null without live numbers. */
export function machineVitals(
  entry: MachineEntry,
  health: MachineHealth,
): Readonly<Record<"cpu" | "memory" | "disk", MachineVital>> | null {
  const snapshot = machineSnapshot(entry);
  if (snapshot === null) return null;
  const cpu = cpuFraction(snapshot);
  const memory = memoryFraction(snapshot);
  const disks = snapshot.disks.filter(isRealVolume);
  const low = health.problems.find((problem) => problem.kind === "disk");
  // The volume in trouble, or the one the machine's work lives on.
  const disk =
    disks.find((candidate) => low?.kind === "disk" && candidate.mount === low.mount) ??
    disks.find((candidate) => candidate.isT3Storage) ??
    disks.find((candidate) => candidate.mount === "/") ??
    disks[0];
  return {
    cpu: {
      percent: cpu === null ? null : percentOf(cpu),
      level: machineProblemLevel(health, "cpu"),
    },
    memory: {
      percent: memory === null ? null : percentOf(memory),
      level: machineProblemLevel(health, "memory", "swap"),
    },
    disk: {
      percent: disk === undefined ? null : percentOf(1 - disk.freeBytes / disk.totalBytes),
      level: low?.level ?? null,
    },
  };
}

export interface MachineGroups<Entry> {
  readonly attention: ReadonlyArray<Entry>;
  readonly healthy: ReadonlyArray<Entry>;
  /** Offline, connecting, or without live numbers. */
  readonly silent: ReadonlyArray<Entry>;
}

/**
 * Red before yellow, then by name. While the same machines need attention they keep the order of
 * `previous`, so a card does not move away from under a finger when its level changes.
 */
export function groupMachines<Entry extends MachineEntry & { readonly health: MachineHealth }>(
  entries: ReadonlyArray<Entry>,
  previous?: MachineGroups<Entry>,
): MachineGroups<Entry> {
  const isProblem = (entry: Entry) => entry.health.problems.length > 0;
  const sorted = [...entries].sort(
    (left, right) =>
      Number(right.health.level === "critical") - Number(left.health.level === "critical") ||
      left.label.localeCompare(right.label),
  );
  const attention = sorted.filter(isProblem);
  const placeOf = new Map(previous?.attention.map((entry, index) => [entry.key, index]));
  const sameMachines =
    attention.length === placeOf.size && attention.every((entry) => placeOf.has(entry.key));
  if (sameMachines) {
    attention.sort((left, right) => placeOf.get(left.key)! - placeOf.get(right.key)!);
  }
  return {
    attention,
    healthy: sorted.filter((entry) => entry.health.level === "good"),
    silent: sorted.filter((entry) => !isProblem(entry) && entry.health.level !== "good"),
  };
}

export const unitName = (unit: string) => unit.replace(/\.service$/, "");

/** Reads a systemd or Docker state. One without a plain word stays as the machine sent it. */
export function machineStateLabel(state: string, m: M): string {
  switch (state) {
    case "active":
    case "running":
      return m(msg("Running"));
    case "inactive":
    case "exited":
      return m(msg("Stopped"));
    case "failed":
      return m(msg("Failed"));
    case "restarting":
      return m(msg("Restarting"));
    default:
      return state;
  }
}

/** `project/worktree` for paths under a worktree root, the folder name otherwise. */
export const shortMachinePath = (path: string) =>
  path.split("/").filter(Boolean).slice(-2).join("/");

const CACHE_TOOLS = {
  bun: "Bun",
  pnpm: "pnpm",
  npm: "npm",
  playwright: "Playwright",
} as const;

export function machineCacheLabel(cache: MachineCache, m: M): string {
  switch (cache.kind) {
    case "cargo-target":
      return m(
        msg`Cargo build in ${{ name: shortMachinePath(cache.path.replace(/\/target$/, "")) }}`,
      );
    case "cargo-registry":
      return m(msg`Cargo registry`);
    default:
      return CACHE_TOOLS[cache.kind];
  }
}

function withCulprit(problem: string, culprit: MachineCulprit | null, m: M): string {
  if (culprit === null) return problem;
  const values = { problem, name: culprit.name };
  return culprit.mostly
    ? m(msg`${{ problem: values.problem }}, mostly ${{ name: values.name }}`)
    : m(msg`${{ problem: values.problem }}, ${{ name: values.name }} uses the most`);
}

function servicesTitle(services: ReadonlyArray<MachineServiceProblem>, m: M): string {
  const only = services.length === 1 ? services[0] : undefined;
  if (only !== undefined) {
    const name = unitName(only.unit);
    return only.failed
      ? m(msg`Service ${{ name }} failed`)
      : m(msg`Service ${{ name }} is not running`);
  }
  const names = services.map((service) => unitName(service.unit)).join(", ");
  return m(msg`${{ count: services.length }} services are down: ${{ names }}`);
}

/** The problem in plain words, with its number and what causes it. */
export function machineProblemTitle(problem: MachineProblem, m: M, locale?: string): string {
  const critical = problem.level === "critical";
  switch (problem.kind) {
    case "cpu": {
      if (problem.fraction === null) return withCulprit(m(msg`CPU overloaded`), problem.culprit, m);
      const percent = percentOf(problem.fraction);
      return withCulprit(
        critical ? m(msg`CPU overloaded at ${{ percent }}%`) : m(msg`CPU at ${{ percent }}%`),
        problem.culprit,
        m,
      );
    }
    case "memory": {
      const free = machineBytes(problem.availableBytes, locale);
      return withCulprit(
        critical
          ? m(msg`Almost out of memory: ${{ free }} left`)
          : m(msg`Low on memory: ${{ free }} left`),
        problem.culprit,
        m,
      );
    }
    case "swap":
      return m(
        msg`Swap almost full: ${{ used: machineBytes(problem.usedBytes, locale) }} of ${{ total: machineBytes(problem.totalBytes, locale) }}`,
      );
    case "io":
      if (problem.stalledPercent === null) return m(msg`Slow disk: work is waiting for it`);
      return m(
        msg`Slow disk: work waited ${{ percent: Math.round(problem.stalledPercent) }}% of the last minute`,
      );
    case "disk": {
      const values = { free: machineBytes(problem.freeBytes, locale), name: problem.name };
      return critical
        ? m(msg`Disk almost full: ${{ free: values.free }} left on ${{ name: values.name }}`)
        : m(msg`Disk filling up: ${{ free: values.free }} left on ${{ name: values.name }}`);
    }
    case "heat":
      if (problem.celsius === null) return m(msg`Heat is slowing the CPU`);
      return problem.throttled
        ? m(msg`Heat is slowing the CPU: ${{ degrees: Math.round(problem.celsius) }} °C`)
        : m(msg`Running hot: ${{ degrees: Math.round(problem.celsius) }} °C`);
    case "battery":
      return m(msg`Battery at ${{ percent: problem.percent }}% and not plugged in`);
    case "services":
      return servicesTitle(problem.services, m);
    case "containers":
      return problem.names.length === 1
        ? m(msg`Container ${{ name: problem.names[0]! }} keeps restarting`)
        : m(
            msg`${{ count: problem.names.length }} containers keep restarting: ${{ names: problem.names.join(", ") }}`,
          );
  }
}

/** What the title leaves out, for the details page; null when there is nothing to add. */
export function machineProblemDetail(
  problem: MachineProblem,
  m: M,
  locale?: string,
): string | null {
  switch (problem.kind) {
    case "cpu":
      if (problem.culprit === null) return null;
      return m(
        msg`${{ name: problem.culprit.name }} uses ${{ cores: formatDecimal(problem.culprit.amount, 1, locale).replace(/[.,]0$/, "") }} of ${plural(
          { count: problem.cores },
          {
            one: part`${{ count: problem.cores }} core`,
            other: part`${{ count: problem.cores }} cores`,
          },
        )}`,
      );
    case "memory":
      if (problem.culprit === null) return null;
      return m(
        msg`${{ name: problem.culprit.name }} uses ${{ used: machineBytes(problem.culprit.amount, locale) }} of ${{ total: machineBytes(problem.totalBytes, locale) }}`,
      );
    case "swap":
      return m(msg`Memory is short too. When both run out, the system ends programs.`);
    case "disk":
      return m(
        msg`${{ percent: percentOf(1 - problem.freeBytes / problem.totalBytes) }}% of ${{ total: machineBytes(problem.totalBytes, locale) }} used`,
      );
    case "services": {
      const names = problem.services
        .filter((service) => !service.restartable)
        .map((service) => unitName(service.unit))
        .join(", ");
      return names === "" ? null : m(msg`Restart ${{ names }} on the machine itself.`);
    }
    case "containers":
      return m(msg`Its log on the machine shows why.`);
    case "io":
    case "heat":
    case "battery":
      return null;
  }
}

/** One of the machine agent's actions, worded for a button and its confirmation. */
export interface MachineFix {
  readonly key: string;
  readonly label: string;
  /** What it acts on, and how much that frees or uses. */
  readonly subject: string;
  readonly amount: string | null;
  readonly title: string;
  readonly description: string | null;
  readonly actions: ReadonlyArray<MachineAction>;
}

export function endProcessFix(group: MachineProcessGroup, m: M): MachineFix {
  return {
    key: `process:${group.name}`,
    label: m(msg({ context: "button, ends a running process" })`End`),
    subject: group.name,
    amount: null,
    title: m(msg`End ${{ name: group.name }}?`),
    description:
      group.count > 1
        ? m(
            msg`Asks all ${{ count: group.processes.length }} processes to quit. Unsaved work in them is lost.`,
          )
        : m(msg`Asks it to quit. Unsaved work in it is lost.`),
    actions: group.processes.map((process) => ({
      type: "killProcess" as const,
      pid: process.pid,
      startTimeMs: process.startTimeMs,
    })),
  };
}

export function cleanBuildFix(cache: MachineCache, m: M, locale?: string): MachineFix {
  const name = machineCacheLabel(cache, m);
  return {
    key: `clean:${cache.path}`,
    label: m(msg({ context: "button, deletes a build folder" })`Clean`),
    subject: name,
    amount: machineBytes(cache.bytes, locale),
    title: m(msg`Clean ${{ name }}?`),
    description: m(msg`The next build there starts from scratch.`),
    actions: [{ type: "cleanTarget", path: cache.path }],
  };
}

export function deleteWorktreeFix(worktree: MachineWorktree, m: M, locale?: string): MachineFix {
  const name = shortMachinePath(worktree.path);
  return {
    key: `worktree:${worktree.path}`,
    label: m(msg({ context: "button, deletes a git worktree" })`Delete`),
    subject: name,
    amount: machineBytes(worktree.uniqueBytes, locale),
    title: m(msg`Delete ${{ name }}?`),
    description: m(msg`Git keeps the branch and refuses if there are uncommitted changes.`),
    actions: [{ type: "deleteWorktree", path: worktree.path }],
  };
}

export function restartServiceFix(unit: string, m: M): MachineFix {
  const name = unitName(unit);
  return {
    key: `service:${unit}`,
    label: m(msg({ context: "button, restarts a background service" })`Restart`),
    subject: name,
    amount: null,
    title: m(msg`Restart ${{ name }}?`),
    description: null,
    actions: [{ type: "restartService", unit }],
  };
}

// T3 Code's own server is one of these, and a process list carries only names.
const RUNS_T3 = /^(node|MainThread)$/;

/** Ends one process, the busiest or largest, since the rest of a group is rarely the cause. */
function endWorstProcessFix(group: MachineProcessGroup, m: M): MachineFix {
  const quit =
    group.count > 1
      ? m(
          msg`Ends the one that uses the most, of ${{ count: group.count }} ${{ name: group.name }} processes. Unsaved work in it is lost.`,
        )
      : m(msg`Asks it to quit. Unsaved work in it is lost.`);
  return {
    // The agent lists a group's processes with the worst first.
    ...endProcessFix({ ...group, processes: group.processes.slice(0, 1) }, m),
    description: RUNS_T3.test(group.name)
      ? `${quit} ${m(msg`If it is T3 Code itself, this machine disconnects.`)}`
      : quit,
  };
}

/** The agent refuses to end itself. Linux cuts process names to 15 characters. */
export const isMachineAgentProcess = (name: string) => name.startsWith("t3-machine-agen");

// Ending one of these takes down T3 Code, the desktop or the machine, so no problem suggests it.
const ESSENTIAL_PROCESS =
  /^(t3|kernel_task|kworker|launchd|systemd|init$|WindowServer|loginwindow|Finder|gnome-shell|sshd|dockerd|containerd)/i;
const MIN_FREED_BYTES = 100 * 1024 ** 2;
const MAX_DISK_FIXES = 3;
const DAY = 24 * 60 * MINUTE;

function diskFixes(
  entry: MachineEntry,
  snapshot: MachineSnapshot,
  full: string,
  m: M,
  locale: string | undefined,
) {
  const slow = entry.card?.slow;
  const mounts = snapshot.disks.map((disk) => disk.mount);
  mounts.sort((left, right) => right.length - left.length);
  const volumeOf = (path: string) =>
    mounts.find((mount) => path.startsWith(mount.endsWith("/") ? mount : `${mount}/`));
  const builds = (slow?.caches ?? []).filter(
    (cache) =>
      cache.kind === "cargo-target" &&
      cache.bytes >= MIN_FREED_BYTES &&
      volumeOf(cache.path) === full,
  );
  // A worktree that changed today is probably still in use.
  const worktrees = (slow?.worktrees ?? []).filter(
    (worktree) =>
      worktree.uniqueBytes >= MIN_FREED_BYTES &&
      snapshot.sampledAt - worktree.modifiedAt > DAY &&
      volumeOf(worktree.path) === full,
  );
  // Builds first: they come back on the next build.
  return [
    ...builds
      .sort((left, right) => right.bytes - left.bytes)
      .map((cache) => cleanBuildFix(cache, m, locale)),
    ...worktrees
      .sort((left, right) => right.uniqueBytes - left.uniqueBytes)
      .map((worktree) => deleteWorktreeFix(worktree, m, locale)),
  ].slice(0, MAX_DISK_FIXES);
}

/** The machine agent's own actions that help with this problem. */
export function machineProblemFixes(
  problem: MachineProblem,
  entry: MachineEntry,
  m: M,
  locale?: string,
): ReadonlyArray<MachineFix> {
  const snapshot = machineSnapshot(entry);
  if (snapshot === null) return [];
  switch (problem.kind) {
    case "cpu":
    case "memory": {
      const groups = problem.kind === "cpu" ? snapshot.topByCpu : snapshot.topByMemory;
      const group = groups.find((candidate) => candidate.name === problem.culprit?.name);
      return group === undefined || ESSENTIAL_PROCESS.test(group.name)
        ? []
        : [endWorstProcessFix(group, m)];
    }
    case "disk":
      return diskFixes(entry, snapshot, problem.mount, m, locale);
    case "services":
      return problem.services
        .filter((service) => service.restartable)
        .map((service) => restartServiceFix(service.unit, m));
    case "swap":
    case "io":
    case "heat":
    case "battery":
    case "containers":
      return [];
  }
}

// What ssh prints last, what the server says when a connection it had stops, and what this client
// says when a T3 Code server does not answer it.
const PLAIN_REASONS: ReadonlyArray<readonly [pattern: RegExp, reason: string]> = [
  [/timed out|stopped answering|did not answer/i, msg("Did not answer in time")],
  [/^failed to fetch remote environment/i, msg("Could not be reached")],
  [/returned undeclared status/i, msg("T3 Code on it is not answering")],
  [/connection refused/i, msg("Refused the SSH connection")],
  [/permission denied/i, msg("Did not accept the SSH key")],
  [/host key verification failed/i, msg("Its SSH host key is new or has changed")],
  [/could not resolve|not known|no address/i, msg("Its address was not found")],
  [/no route to host|network is|host is down/i, msg("No network route to it")],
  [/connection .*closed|closed by|connection reset|broken pipe/i, msg("The connection closed")],
];

function silenceReason({ reason }: MachineSilence, m: M) {
  const error = reason?.error ?? null;
  const plain =
    error === null ? undefined : PLAIN_REASONS.find(([pattern]) => pattern.test(error))?.[1];
  return {
    raw: error,
    original: reason === null ? null : connectionErrorText(reason, m),
    plain: plain === undefined ? null : m(plain),
  };
}

/** The error as ssh or the server worded it, when `machineSilenceLabel` says it more plainly. */
export function machineSilenceDetail(silence: MachineSilence, m: M): string | null {
  const { raw, plain } = silenceReason(silence, m);
  return plain === null ? null : raw;
}

/** Why a machine shows no live numbers, in a few words. */
export function machineSilenceLabel(silence: MachineSilence, m: M): string {
  const { original, plain } = silenceReason(silence, m);
  const reason = plain ?? original;
  switch (silence.kind) {
    case "offline":
      return reason ?? m(msg("Offline"));
    case "connecting":
      return reason ?? m(msg("Connecting…"));
    case "installing":
      return m(msg("Installing the machine agent…"));
    case "unsupported":
      return reason ?? m(msg("Not supported"));
    case "waiting":
      return m(msg("Waiting for the first reading"));
    case "noData":
      return m(msg("Online, but sends no live data"));
  }
}

/** The verdict in a word, for a status label that does not rely on colour. */
export function machineHealthLabel(level: MachineHealthLevel, m: M): string {
  switch (level) {
    case "critical":
      return m(msg({ context: "health of a computer" })`Critical`);
    case "warning":
      return m(msg({ context: "health of a computer" })`Warning`);
    case "good":
      return m(msg({ context: "health of a computer" })`Healthy`);
    case "offline":
      return m(msg("Offline"));
    case "connecting":
      return m(msg("Connecting…"));
    case "unknown":
      return m(msg({ context: "health of a computer" })`No live data`);
  }
}

/** What the machine is, how long it has run, and the environment it is relayed through. */
export function machineSummary(entry: MachineEntry, m: M): string {
  const snapshot = machineSnapshot(entry);
  return [
    entry.kind === "ssh" ? "SSH" : null,
    entry.card?.osName ?? null,
    snapshot === null || snapshot.uptimeSeconds === 0
      ? null
      : m(msg`Up ${{ duration: formatDuration(snapshot.uptimeSeconds * 1000, m) }}`),
    entry.via === null ? null : m(msg`via ${{ name: entry.via.label }}`),
  ]
    .filter((part) => part !== null)
    .join(" · ");
}
