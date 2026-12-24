import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { MachineCard, MachineSlow, MachineSnapshot } from "@t3tools/contracts/machineAgent";
import {
  CALM_HOST_PRESSURE,
  type HostDiskSnapshot,
  type HostPressure,
} from "@t3tools/contracts/resourceTelemetry";
import { describe, expect, it } from "@effect/vitest";
import { mSource } from "gt-i18n";

import {
  groupMachines,
  type MachineHealth,
  machineHealth,
  machineProblemDetail,
  machineProblemFixes,
  machineProblemTitle,
  machineSilenceLabel,
  machineVitals,
} from "./machinePresentation.ts";
import type { MachineEntry } from "./state/machines.ts";

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;
const START = 1_000_000_000_000;

const ROOT: HostDiskSnapshot = { mount: "/", freeBytes: 200 * GIB, totalBytes: 500 * GIB };

const process = (name: string, cpuCores: number, memoryBytes = 0) => ({
  name,
  count: 1,
  cpuCores,
  memoryBytes,
  processes: [{ pid: 10, startTimeMs: 1 }],
});

const SPIKE = { utilization: 1, utilization1m: null };
const EXITED = { name: "migrate", state: "exited" };
function battery(percent: number, onPower = false) {
  return {
    percent,
    charging: onPower,
    onPower,
    healthPercent: null,
    chargeLimitPercent: null,
  };
}

interface Sample {
  readonly at?: number;
  readonly cpu?: Partial<MachineSnapshot["cpu"]>;
  readonly memory?: Partial<MachineSnapshot["memory"]>;
  readonly rest?: Partial<Omit<MachineSnapshot, "cpu" | "memory">>;
  readonly pressure?: Partial<HostPressure>;
  readonly slow?: Partial<MachineSlow>;
  readonly card?: Partial<MachineCard>;
  readonly entry?: Partial<MachineEntry>;
}

/** A calm Linux machine with 8 cores and 16 GB, changed by what a test names. */
function machine(sample: Sample = {}): MachineEntry {
  const card: MachineCard = {
    id: "box",
    kind: "ssh",
    label: "box",
    status: "online",
    error: null,
    agentVersion: "0.1.0",
    osName: "Arch Linux",
    kernel: null,
    t3Version: null,
    snapshot: {
      sampledAt: sample.at ?? START,
      uptimeSeconds: 3600,
      cpu: {
        count: 8,
        utilization: 0.1,
        utilization1m: 0.1,
        loadAverage: null,
        pressureSome60: 0,
        ...sample.cpu,
      },
      memory: {
        totalBytes: 16 * GIB,
        availableBytes: 8 * GIB,
        swapTotalBytes: 0,
        swapUsedBytes: 0,
        zramUsedBytes: null,
        pressureSome10: 0,
        pressureFull10: 0,
        darwinPressureLevel: null,
        ...sample.memory,
      },
      ioPressureFull60: 0,
      disks: [ROOT],
      cpuTemperatureCelsius: 50,
      fansRpm: null,
      thermalThrottled: false,
      battery: null,
      topByCpu: [],
      topByMemory: [],
      ...sample.rest,
    },
    slow: {
      services: null,
      containers: null,
      devServers: null,
      pendingUpdates: null,
      worktrees: null,
      caches: null,
      worktreesScannedAt: null,
      ...sample.slow,
    },
    pressure: { ...CALM_HOST_PRESSURE, ...sample.pressure },
    threads: [],
    latencyMs: null,
    tailscale: null,
    ...sample.card,
  };
  return {
    key: "ssh:mini:box",
    kind: "ssh",
    label: "box",
    environmentId: EnvironmentId.make("mini"),
    via: null,
    reachable: true,
    lostServer: null,
    error: null,
    card,
    history: [],
    ...sample.entry,
  };
}

/** The verdict after each sample in turn, five seconds apart as the agent sends them. */
function verdicts(samples: ReadonlyArray<Sample>): ReadonlyArray<MachineHealth> {
  const results: MachineHealth[] = [];
  for (const [index, sample] of samples.entries()) {
    results.push(
      machineHealth(machine({ at: START + index * 5_000, ...sample }), results.at(-1) ?? null),
    );
  }
  return results;
}

const levels = (samples: ReadonlyArray<Sample>) => verdicts(samples).map((health) => health.level);
const titles = (health: MachineHealth) =>
  health.problems.map((problem) => machineProblemTitle(problem, mSource));

describe("machineHealth", () => {
  it("is good only with live numbers and no problem", () => {
    expect(machineHealth(machine())).toMatchObject({ level: "good", problems: [], silence: null });
  });

  it.each<{ readonly name: string; readonly sample: Sample; readonly expected: string }>([
    {
      name: "a CPU that was full for a minute, with nothing waiting yet",
      sample: {
        cpu: { utilization1m: 1 },
        rest: { topByCpu: [process("node", 6.2), process("zsh", 0.4)] },
      },
      expected: "warning: CPU at 100%, mostly node",
    },
    {
      name: "a CPU with work waiting for it",
      sample: {
        cpu: { utilization1m: 0.97 },
        pressure: { cpu: "severe" },
        rest: { topByCpu: [process("rustc", 2.4)] },
      },
      expected: "critical: CPU overloaded at 97%, rustc uses the most",
    },
    {
      name: "a full CPU without one program to blame",
      sample: { cpu: { utilization1m: 0.95 }, rest: { topByCpu: [process("zsh", 0.6)] } },
      expected: "warning: CPU at 95%",
    },
    {
      name: "memory the system reports as stalling",
      sample: {
        memory: { availableBytes: 0.5 * GIB },
        pressure: { memory: "severe" },
        rest: { topByMemory: [process("chrome", 0, 9 * GIB)] },
      },
      expected: "critical: Almost out of memory: 512 MB left, mostly chrome",
    },
    {
      name: "Linux memory about to run out",
      sample: { memory: { availableBytes: 0.7 * GIB } },
      expected: "warning: Low on memory: 717 MB left",
    },
    {
      name: "full swap while memory is short",
      sample: {
        memory: { availableBytes: 2 * GIB, swapTotalBytes: 8 * GIB, swapUsedBytes: 7.8 * GIB },
      },
      expected: "warning: Swap almost full: 7.8 GB of 8 GB",
    },
    {
      name: "storage that holds all work up",
      sample: { pressure: { io: "severe" }, rest: { ioPressureFull60: 34.4 } },
      expected: "critical: Slow disk: work waited 34% of the last minute",
    },
    {
      name: "a volume that is almost full",
      sample: { rest: { disks: [{ ...ROOT, freeBytes: 4 * GIB }] } },
      expected: "critical: Disk almost full: 4 GB left on /",
    },
    {
      name: "a volume that is filling up",
      sample: { rest: { disks: [ROOT, { ...ROOT, mount: "/work", freeBytes: 18 * GIB }] } },
      expected: "warning: Disk filling up: 18 GB left on /work",
    },
    {
      name: "a low battery",
      sample: { rest: { battery: battery(18) } },
      expected: "warning: Battery at 18% and not plugged in",
    },
    {
      name: "a battery about to run out",
      sample: { rest: { battery: battery(8) } },
      expected: "critical: Battery at 8% and not plugged in",
    },
    {
      name: "a failed service",
      sample: { slow: { services: { failedUnits: ["nginx.service"], watched: [] } } },
      expected: "warning: Service nginx failed",
    },
    {
      name: "a watched service that stopped",
      sample: {
        slow: {
          services: {
            failedUnits: [],
            watched: [
              { unit: "t3.service", scope: "user", state: "inactive" },
              { unit: "sync.service", scope: "user", state: "activating" },
            ],
          },
        },
      },
      expected: "warning: Service t3 is not running",
    },
    {
      name: "a container that keeps restarting",
      sample: {
        slow: {
          containers: [
            { name: "web", state: "restarting" },
            { name: "migrate", state: "exited" },
          ],
        },
      },
      expected: "warning: Container web keeps restarting",
    },
  ])("reports $name", ({ sample, expected }) => {
    const health = machineHealth(machine(sample));
    expect(titles(health).map((title) => `${health.level}: ${title}`)).toEqual([expected]);
  });

  it("writes decimals the way the reader's language does", () => {
    const swap = machineHealth(
      machine({
        memory: { availableBytes: 2 * GIB, swapTotalBytes: 8 * GIB, swapUsedBytes: 7.8 * GIB },
      }),
    ).problems[0]!;
    expect(machineProblemTitle(swap, mSource, "de")).toBe("Swap almost full: 7,8 GB of 8 GB");
    const cpu = machineHealth(
      machine({ cpu: { utilization1m: 1 }, rest: { topByCpu: [process("node", 6.2)] } }),
    ).problems[0]!;
    expect(machineProblemDetail(cpu, mSource, "de")).toBe("node uses 6,2 of 8 cores");
    expect(machineProblemDetail(cpu, mSource)).toBe("node uses 6.2 of 8 cores");
  });

  it.each<{ readonly name: string; readonly sample: Sample }>([
    { name: "one busy sample", sample: { cpu: { utilization: 1, utilization1m: 0.4 } } },
    { name: "one busy sample before there is an average", sample: { cpu: SPIKE } },
    {
      name: "full swap with memory to spare",
      sample: { memory: { swapTotalBytes: 8 * GIB, swapUsedBytes: 8 * GIB } },
    },
    {
      name: "the little memory macOS leaves free while it reports no pressure",
      sample: { memory: { availableBytes: 0.3 * GIB, darwinPressureLevel: 1 } },
    },
    {
      name: "a mounted disk image",
      sample: {
        rest: {
          disks: [ROOT, { mount: "/Volumes/App", freeBytes: 0, totalBytes: 600 * MIB }],
        },
        // The server grades the volume with the least space, which is the image.
        pressure: { disk: "severe", diskFreeBytes: 0 },
      },
    },
    { name: "a low battery that charges", sample: { rest: { battery: battery(5, true) } } },
    { name: "a container that finished", sample: { slow: { containers: [EXITED] } } },
    {
      name: "a service whose state is unknown",
      sample: {
        slow: {
          services: {
            failedUnits: [],
            watched: [{ unit: "x.service", scope: "user", state: "unknown" }],
          },
        },
      },
    },
  ])("does not report $name", ({ sample }) => {
    expect(machineHealth(machine(sample)).level).toBe("good");
  });

  it("lists every problem, the worst first", () => {
    const health = machineHealth(
      machine({
        cpu: { utilization1m: 1 },
        slow: { services: { failedUnits: ["nginx.service"], watched: [] } },
        rest: {
          disks: [
            { ...ROOT, freeBytes: 15 * GIB },
            { ...ROOT, mount: "/data", freeBytes: 1 * GIB },
          ],
        },
      }),
    );
    expect(health.problems.map((problem) => [problem.kind, problem.level])).toEqual([
      ["disk", "critical"],
      ["disk", "warning"],
      ["cpu", "warning"],
      ["services", "warning"],
    ]);
    expect(health.level).toBe("critical");
  });

  it("does not flicker while a reading hovers around its limit", () => {
    const cpu = (utilization1m: number): Sample => ({ cpu: { utilization1m } });
    expect(levels([0.89, 0.91, 0.89, 0.81, 0.79, 0.89].map(cpu))).toEqual([
      "good",
      "warning",
      "warning",
      "warning",
      "good",
      "good",
    ]);
    const disk = (free: number): Sample => ({
      rest: { disks: [{ ...ROOT, freeBytes: free * GIB }] },
    });
    expect(levels([5.1, 4.9, 5.1, 6.2, 6.3, 20.5, 25.1, 20.5].map(disk))).toEqual([
      "warning",
      "critical",
      "critical",
      "critical",
      "warning",
      "warning",
      "good",
      "good",
    ]);
    const memory = (free: number): Sample => ({ memory: { availableBytes: free * 16 * GIB } });
    expect(levels([0.06, 0.04, 0.06, 0.09].map(memory))).toEqual([
      "good",
      "warning",
      "warning",
      "good",
    ]);
  });

  it("gives the same verdict when it judges the same sample again", () => {
    const entry = machine({
      cpu: { utilization1m: 0.95 },
      rest: { cpuTemperatureCelsius: 95, disks: [{ ...ROOT, freeBytes: 4 * GIB }] },
    });
    const first = machineHealth(entry);
    expect(machineHealth(entry, first)).toEqual(first);
  });

  it("reports heat once it lasts, and until the machine cools down", () => {
    const heat = (cpuTemperatureCelsius: number): Sample => ({ rest: { cpuTemperatureCelsius } });
    expect(levels([95, 70, 95, 95, 95, 95, 95, 95].map(heat))).not.toContain("warning");
    expect(levels([95, 95, 95, 95, 95, 95, 95, 85, 79].map(heat)).slice(-4)).toEqual([
      "good",
      "warning",
      "warning",
      "good",
    ]);
    const throttled = verdicts(
      Array.from({ length: 7 }, () => ({
        rest: { cpuTemperatureCelsius: 88, thermalThrottled: true },
      })),
    );
    expect(titles(throttled.at(-1)!)).toEqual(["Heat is slowing the CPU: 88 °C"]);
  });

  it("waits a minute before it calls a CPU without an average busy", () => {
    const samples = Array.from({ length: 13 }, (): Sample => ({ cpu: SPIKE }));
    expect(levels(samples).slice(-2)).toEqual(["good", "warning"]);
    // The page was closed in between, so nothing says it stayed busy.
    const [first] = verdicts([{ cpu: SPIKE }]);
    expect(machineHealth(machine({ at: START + 10 * 60_000, cpu: SPIKE }), first!).level).toBe(
      "good",
    );
  });

  it("never disagrees with the server's own warning about the machine", () => {
    const environment = {
      connection: { phase: "connected", error: null, traceId: null },
      hostPressure: { ...CALM_HOST_PRESSURE, disk: "severe", memory: "severe" },
    } as const;
    const health = machineHealth(
      machine({
        rest: { disks: [ROOT, { ...ROOT, mount: "/home", isT3Storage: true }] },
        entry: { kind: "environment" },
      }),
      null,
      environment,
    );
    expect(health.problems).toMatchObject([
      { kind: "disk", level: "critical", mount: "/home" },
      { kind: "memory", level: "critical" },
    ]);
  });
});

describe("a machine without live numbers", () => {
  const silent = (sample: Sample, previous: MachineHealth | null = null) => {
    const health = machineHealth(machine(sample), previous);
    return [health.level, machineSilenceLabel(health.silence!, mSource)];
  };
  const offline = (error: string): Sample => ({ card: { status: "offline", error } });

  it.each([
    ["ssh: connect to host 10.0.0.9 port 22: Operation timed out", "Did not answer in time"],
    ["ssh: connect to host box port 22: Connection refused", "Refused the SSH connection"],
    ["me@box: Permission denied (publickey).", "Did not accept the SSH key"],
    ["Host key verification failed.", "Its SSH host key is new or has changed"],
    ["ssh: Could not resolve hostname box: nodename nor servname", "Its address was not found"],
    ["The connection to the machine closed.", "The connection closed"],
    ["kex_exchange_identification: banner line too long", null],
  ])("says why it is offline: %s", (error, plain) => {
    expect(silent(offline(error))).toEqual(["offline", plain ?? error]);
  });

  it("stays offline with its reason while the server retries it", () => {
    const down = machineHealth(machine(offline("ssh: connect to host box: Connection refused")));
    expect(silent({ card: { status: "connecting" } }, down)).toEqual([
      "offline",
      "Refused the SSH connection",
    ]);
    expect(machineHealth(machine(), down).level).toBe("good");
    expect(silent({ card: { status: "connecting" } })).toEqual(["connecting", "Connecting…"]);
  });

  it("never calls missing data healthy or broken", () => {
    const unanswered: Partial<MachineEntry> = { kind: "environment", card: null };
    expect([
      silent({ card: { snapshot: null } })[0],
      silent({ card: { status: "unsupported" } })[0],
      silent({ entry: unanswered })[0],
      silent({ entry: { ...unanswered, reachable: false } })[0],
    ]).toEqual(["unknown", "unknown", "unknown", "connecting"]);
    expect(
      machineVitals(machine({ card: { snapshot: null } }), machineHealth(machine())),
    ).toBeNull();
  });

  it("explains a connection of its own from the connection's state", () => {
    const entry = machine({ entry: { kind: "environment", reachable: false, card: null } });
    const judge = (phase: "connecting" | "reconnecting" | "error", error: string | null) => {
      const health = machineHealth(entry, null, {
        connection: { phase, error, traceId: null },
        hostPressure: undefined,
      });
      return [health.level, machineSilenceLabel(health.silence!, mSource)];
    };
    expect(judge("connecting", null)).toEqual(["connecting", "Connecting…"]);
    expect(judge("reconnecting", "Relay rejected the token")).toEqual([
      "offline",
      "Relay rejected the token",
    ]);
    const endpoint = "https://box.example/.well-known/t3/environment";
    expect(
      [
        `Remote environment endpoint ${endpoint} returned undeclared status 502.`,
        `Remote environment endpoint ${endpoint} timed out after 10000ms.`,
        `Failed to fetch remote environment endpoint ${endpoint} (TypeError: connection refused).`,
      ].map((error) => judge("reconnecting", error)[1]),
    ).toEqual(["T3 Code on it is not answering", "Did not answer in time", "Could not be reached"]);
  });
});

describe("groupMachines", () => {
  const entry = (label: string, sample: Sample) => {
    const merged = machine({ ...sample, entry: { key: label, label } });
    return { ...merged, health: machineHealth(merged) };
  };

  it("puts red before yellow and keeps healthy and silent machines apart", () => {
    const groups = groupMachines([
      entry("calm", {}),
      entry("busy", { cpu: { utilization1m: 1 } }),
      entry("gone", { card: { status: "offline" } }),
      entry("full", { rest: { disks: [{ ...ROOT, freeBytes: 0 }] } }),
    ]);
    expect(
      [groups.attention, groups.healthy, groups.silent].map((group) =>
        group.map((member) => member.label),
      ),
    ).toEqual([["full", "busy"], ["calm"], ["gone"]]);
  });

  it("moves a card only when other machines start or stop needing attention", () => {
    const yellow: Sample = { cpu: { utilization1m: 1 } };
    const red: Sample = { rest: { disks: [{ ...ROOT, freeBytes: 0 }] } };
    const labels = (groups: ReturnType<typeof groupMachines>) =>
      groups.attention.map((member) => member.label);
    const before = groupMachines([entry("a", red), entry("b", yellow)]);
    const changed = [entry("a", yellow), entry("b", red)];
    expect(labels(groupMachines(changed, before))).toEqual(["a", "b"]);
    expect(labels(groupMachines([...changed, entry("c", red)], before))).toEqual(["b", "c", "a"]);
  });
});

describe("machineProblemFixes", () => {
  const fixes = (sample: Sample) => {
    const entry = machine(sample);
    return machineHealth(entry).problems.flatMap((problem) =>
      machineProblemFixes(problem, entry, mSource).map((fix) => fix.key),
    );
  };

  it("offers what frees space on the full volume, builds before untouched worktrees", () => {
    const DAY = 24 * 60 * 60_000;
    const worktree = (path: string, uniqueBytes: number, age: number) => ({
      path,
      totalBytes: uniqueBytes,
      uniqueBytes,
      modifiedAt: START - age,
    });
    expect(
      fixes({
        rest: {
          disks: [
            { ...ROOT, freeBytes: 1 * GIB },
            { ...ROOT, mount: "/work" },
          ],
        },
        slow: {
          caches: [
            { kind: "cargo-target", path: "/home/me/a/target", bytes: 2 * GIB },
            { kind: "cargo-target", path: "/work/b/target", bytes: 9 * GIB },
            { kind: "npm", path: "/home/me/.npm", bytes: 9 * GIB },
          ],
          worktrees: [
            worktree("/home/me/wt/old", 3 * GIB, 5 * DAY),
            worktree("/home/me/wt/today", 5 * GIB, DAY / 2),
            worktree("/home/me/wt/tiny", 5 * MIB, 5 * DAY),
          ],
        },
      }),
    ).toEqual(["clean:/home/me/a/target", "worktree:/home/me/wt/old"]);
  });

  it("ends only the process that uses the most, and says when it may be T3 Code's own server", () => {
    const entry = machine({
      cpu: { utilization1m: 1 },
      rest: {
        topByCpu: [
          {
            ...process("node", 7),
            count: 12,
            processes: [
              { pid: 10, startTimeMs: 1 },
              { pid: 11, startTimeMs: 2 },
            ],
          },
        ],
      },
    });
    const [fix] = machineProblemFixes(machineHealth(entry).problems[0]!, entry, mSource);
    expect(fix?.actions).toEqual([{ type: "killProcess", pid: 10, startTimeMs: 1 }]);
    expect(fix?.description).toContain("If it is T3 Code itself, this machine disconnects.");
  });

  it("does not suggest ending what keeps the machine or T3 Code running", () => {
    const busy = (name: string): Sample => ({
      cpu: { utilization1m: 1 },
      rest: { topByCpu: [process(name, 7)] },
    });
    expect(fixes(busy("node"))).toEqual(["process:node"]);
    expect(
      ["T3 Code Helper", "kernel_task", "systemd"].flatMap((name) => fixes(busy(name))),
    ).toEqual([]);
  });
});
