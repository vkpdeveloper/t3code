import type { MachineCard, MachineSnapshot } from "@t3tools/contracts";
import { describe, expect, it } from "@effect/vitest";

import { applyMachinesEvent, type MachinesState } from "./machines.ts";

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
