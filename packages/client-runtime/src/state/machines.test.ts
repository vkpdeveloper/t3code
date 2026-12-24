import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { MachineCard, MachineSnapshot } from "@t3tools/contracts/machineAgent";
import { describe, expect, it } from "@effect/vitest";

import {
  applyMachinesEvent,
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
