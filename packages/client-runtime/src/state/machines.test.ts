import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { MachineCard, MachineSnapshot } from "@t3tools/contracts/machineAgent";
import type { HostResourcesSnapshot } from "@t3tools/contracts/resourceTelemetry";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as AtomRegistry from "effect/reactivity/AtomRegistry";
import { afterEach, describe, expect, it, vi } from "@effect/vitest";
import { mSource } from "gt-i18n";
import type {
  EnvironmentConnectionPhase,
  EnvironmentPresentation,
} from "../connection/presentation.ts";
import { machineSilenceLabel } from "../machinePresentation.ts";
import {
  applyMachinesEvent,
  createMachinesViewAtom,
  type MachineSource,
  type MachinesState,
  mergeMachineSources,
} from "./machines.ts";

const card = (id: string): MachineCard => ({
  id,
  kind: "ssh",
  label: id,
  status: "online",
  error: null,
  agentVersion: "0.1.0",
  osName: null,
  kernel: null,
  t3Version: null,
  snapshot: null,
  slow: null,
  pressure: null,
  threads: [],
  latencyMs: null,
  tailscale: null,
});

const snapshot = { sampledAt: 0 } as MachineSnapshot;
const pressure = { memory: "none", cpu: "none", io: "none", disk: "none" } as const;
const point = (sampledAt: number) => ({ sampledAt, cpuUtilization: 0.5, memoryUsedBytes: 1 });

describe("applyMachinesEvent", () => {
  it("ignores changes until the full state arrives", () => {
    expect(applyMachinesEvent(null, { type: "removed", id: "a" })).toBeNull();
  });

  it("keeps an hour of history per card as samples arrive", () => {
    const hour = 60 * 60_000;
    let state: MachinesState | null = applyMachinesEvent(null, {
      type: "cards",
      cards: [card("a")],
      history: { a: [point(0), point(hour / 2)] },
    });
    state = applyMachinesEvent(state, {
      type: "sample",
      id: "a",
      snapshot,
      pressure: { ...pressure, diskFreeBytes: null, heaviestAgents: [] },
      latencyMs: 12,
      point: point(hour + 1),
    });
    expect(state?.history.a?.map((entry) => entry.sampledAt)).toEqual([hour / 2, hour + 1]);
    expect(state?.cards[0]?.latencyMs).toBe(12);
  });

  it("adds, replaces and removes cards", () => {
    let state = applyMachinesEvent(null, { type: "cards", cards: [card("a")], history: {} });
    state = applyMachinesEvent(state, { type: "card", card: card("b"), history: [point(1)] });
    state = applyMachinesEvent(state, {
      type: "card",
      card: { ...card("a"), status: "offline" },
    });
    state = applyMachinesEvent(state, { type: "removed", id: "b" });
    expect(state?.cards.map((entry) => [entry.id, entry.status])).toEqual([["a", "offline"]]);
    expect(state?.history).toEqual({});
  });
});

describe("mergeMachineSources", () => {
  const miniId = EnvironmentId.make("mini");
  const dellId = EnvironmentId.make("dell");
  const local = (hostname: string): MachineCard => ({ ...card("local"), kind: "local", hostname });
  const ssh = (id: string, hostname: string | null, status: MachineCard["status"] = "online") => ({
    ...card(id),
    hostname,
    status,
  });
  const source = (
    environmentId: EnvironmentId,
    label: string,
    cards: MachineCard[],
    linked: MachineSource["linked"] = [],
  ): MachineSource => ({
    environmentId,
    label,
    connected: true,
    stale: false,
    machines: { cards, history: {} },
    linked,
  });
  const keys = (sources: MachineSource[]) => mergeMachineSources(sources).map((entry) => entry.key);

  it("lists a linked environment once, preferring a direct connection over the relay", () => {
    const relayed = [
      { environmentId: dellId, label: "dell", machines: null, error: null },
    ] as const;
    expect(keys([source(miniId, "Mac mini", [local("macmini")], relayed)])).toEqual([
      "environment:mini",
      "environment:dell",
    ]);
    const viaMini = mergeMachineSources([
      source(miniId, "Mac mini", [local("macmini")], relayed),
      source(dellId, "dell", [local("dell")]),
    ]).find((entry) => entry.environmentId === dellId);
    expect(viaMini?.via).toBeNull();
  });

  it("hides an SSH machine that is also an environment, even before that one reports", () => {
    const offlineDell = { ...source(dellId, "dell", []), connected: false, machines: null };
    expect(
      keys([source(miniId, "Mac mini", [local("macmini"), ssh("box", "dell.local")]), offlineDell]),
    ).toEqual(["environment:mini", "environment:dell"]);
  });

  it("shows an SSH machine two servers reach once, keeping the one that is online", () => {
    const air = EnvironmentId.make("air");
    expect(
      keys([
        source(miniId, "Mac mini", [ssh("msi", "msi", "offline")]),
        source(air, "MacBook Air", [ssh("msi-box", "MSI")]),
      ]),
    ).toEqual(["environment:mini", "environment:air", "ssh:air:msi-box"]);
  });

  it("prefers the direct view of an SSH machine over a relayed one, so it can be removed", () => {
    const dell = source(dellId, "dell", [local("dell"), ssh("aws", null, "offline")]);
    const linked = [
      { environmentId: dellId, label: "dell", machines: dell.machines, error: null },
    ];
    const mini = source(miniId, "Mac mini", [local("macmini")], linked);
    const aws = mergeMachineSources([mini, dell]).filter((entry) => entry.kind === "ssh");
    expect(aws.map((entry) => [entry.key, entry.via])).toEqual([["ssh:dell:aws", null]]);
  });

  it("shows a machine two environments serve once, keeping the one that reports", () => {
    const stale = EnvironmentId.make("stale");
    const dev = EnvironmentId.make("dev");
    const offlineStale = { ...source(stale, "macmini", []), connected: false, machines: null };
    expect(keys([offlineStale, source(miniId, "Mac mini", [local("macmini")])])).toEqual([
      "environment:mini",
    ]);
    expect(
      keys([
        source(miniId, "Mac mini", [local("macmini")]),
        source(dev, "dev", [local("macmini")]),
      ]),
    ).toEqual(["environment:mini"]);
  });
});

describe("createMachinesViewAtom", () => {
  const mini = EnvironmentId.make("mini");
  const presentations = (phase: EnvironmentConnectionPhase) =>
    new Map([
      [
        mini,
        {
          entry: { enabled: true, target: { label: "Mini" } },
          connection: { phase, error: null, traceId: null },
          serverConfig: null,
        } as unknown as EnvironmentPresentation,
      ],
    ]);
  const live: MachineSnapshot = {
    sampledAt: 1,
    uptimeSeconds: 1,
    cpu: {
      count: 4,
      utilization: 0.1,
      utilization1m: 0.1,
      loadAverage: null,
      pressureSome60: null,
    },
    memory: {
      totalBytes: 8,
      availableBytes: 4,
      swapTotalBytes: 0,
      swapUsedBytes: 0,
      zramUsedBytes: null,
      pressureSome10: null,
      pressureFull10: null,
      darwinPressureLevel: null,
    },
    ioPressureFull60: null,
    disks: [],
    cpuTemperatureCelsius: null,
    fansRpm: null,
    thermalThrottled: null,
    battery: null,
    topByCpu: [],
    topByMemory: [],
  };
  const view = (cards: ReadonlyArray<MachineCard>, sample: HostResourcesSnapshot | null = null) => {
    const connection = Atom.make(presentations("connected"));
    const state = Atom.make(AsyncResult.success<MachinesState>({ cards, history: {} }));
    const atom = createMachinesViewAtom({
      label: "test",
      machines: {
        state: () => state,
        linked: () => Atom.make(AsyncResult.success([])),
      },
      catalogValueAtom: Atom.make({ isReady: true, entries: new Map() }),
      presentationsAtom: connection,
      hostResources: () =>
        Atom.make(sample === null ? AsyncResult.initial() : AsyncResult.success(sample)),
    });
    const registry = AtomRegistry.make();
    registry.mount(atom);
    return {
      entries: () => registry.get(atom).entries,
      connect: (phase: EnvironmentConnectionPhase) =>
        registry.set(connection, presentations(phase)),
      update: (next: ReadonlyArray<MachineCard>) =>
        registry.set(state, AsyncResult.success<MachinesState>({ cards: next, history: {} })),
    };
  };

  it("keeps every other machine's entry when one machine changes", () => {
    const local: MachineCard = { ...card("local"), kind: "local", snapshot: live };
    const box: MachineCard = { ...card("box"), snapshot: live };
    const machines = view([local, box]);
    const before = machines.entries();
    machines.update([
      local,
      { ...box, snapshot: { ...live, cpu: { ...live.cpu, utilization1m: 1 } } },
    ]);
    const after = machines.entries();
    expect(after[0]).toBe(before[0]);
    expect(after.map((entry) => entry.health.level)).toEqual(["good", "warning"]);
  });

  describe("when the server drops", () => {
    afterEach(() => {
      vi.useRealTimers();
    });

    it("keeps its machines through a short reconnect, then says which server is gone", () => {
      vi.useFakeTimers();
      const machines = view([{ ...card("box"), snapshot: live }]);
      const box = () => machines.entries().find((entry) => entry.label === "box")!.health;
      machines.connect("reconnecting");
      vi.advanceTimersByTime(19_000);
      expect(box().level).toBe("good");
      vi.advanceTimersByTime(1_000);
      expect([box().level, machineSilenceLabel(box().silence!, mSource)]).toEqual([
        "offline",
        "Reached through Mini, which is not connected",
      ]);
      machines.connect("connected");
      expect(box().level).toBe("good");
    });

    it("keeps the readings while the restarted server reaches its machines again", () => {
      vi.useFakeTimers();
      const machines = view([{ ...card("box"), snapshot: live }]);
      const level = () => machines.entries().find((entry) => entry.label === "box")!.health.level;
      const reconnecting: MachineCard = { ...card("box"), status: "connecting" };
      machines.update([reconnecting]);
      vi.advanceTimersByTime(19_000);
      expect(level()).toBe("good");
      vi.advanceTimersByTime(1_000);
      expect(level()).toBe("connecting");

      machines.update([{ ...card("box"), snapshot: live }]);
      machines.update([{ ...reconnecting, error: "Permission denied" }]);
      expect(level()).toBe("connecting");
    });
  });

  it("judges an environment without a machine agent by its server's own sample", () => {
    const [entry] = view([], {
      sampledAt: 1,
      cpuUtilization: 0.2,
      cpuCount: 2,
      availableMemoryBytes: 4,
      totalMemoryBytes: 8,
      disks: [{ mount: "/", freeBytes: 1, totalBytes: 100 }],
    }).entries();
    expect(entry?.health.problems).toMatchObject([{ kind: "disk", level: "critical" }]);
  });
});
