import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { EnvironmentMachineKind } from "@t3tools/contracts/environment";
import {
  type LinkedMachinesStreamEvent,
  LOCAL_MACHINE_CARD_ID,
  type MachineAction,
  type MachineCard,
  type MachineHistoryPoint,
  type MachinesStreamEvent,
} from "@t3tools/contracts/machineAgent";
import type { HostPressure, HostResourcesSnapshot } from "@t3tools/contracts/resourceTelemetry";
import { WS_METHODS } from "@t3tools/contracts/rpc";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Cause from "effect/Cause";
import * as Option from "effect/Option";
import * as Stream from "effect/Stream";
import type { EnvironmentPresentation } from "../connection/presentation.ts";
import type { EnvironmentRegistry } from "../connection/registry.ts";
import {
  groupMachines,
  type MachineGroups,
  type MachineHealth,
  machineHealth,
  machineSnapshot,
} from "../machinePresentation.ts";
import type { EnvironmentCatalogState } from "./connections.ts";
import {
  createEnvironmentRpcCommand,
  createEnvironmentRpcSubscriptionAtomFamily,
} from "./runtime.ts";

export interface MachinesState {
  readonly cards: ReadonlyArray<MachineCard>;
  /** The last hour per card id, oldest first. */
  readonly history: Readonly<Record<string, ReadonlyArray<MachineHistoryPoint>>>;
}

const HISTORY_WINDOW_MS = 60 * 60_000;
const NO_HISTORY: ReadonlyArray<MachineHistoryPoint> = [];

/** Folds one server event into the state. The server sends the full state first on every (re)subscribe. */
export function applyMachinesEvent(
  state: MachinesState | null,
  event: MachinesStreamEvent,
): MachinesState | null {
  if (event.type === "cards") return { cards: event.cards, history: event.history };
  if (state === null) return null;
  switch (event.type) {
    case "removed": {
      const { [event.id]: _removed, ...history } = state.history;
      return { cards: state.cards.filter((card) => card.id !== event.id), history };
    }
    case "card": {
      const exists = state.cards.some((card) => card.id === event.card.id);
      return {
        cards: exists
          ? state.cards.map((card) => (card.id === event.card.id ? event.card : card))
          : [...state.cards, event.card],
        history:
          event.history === undefined
            ? state.history
            : { ...state.history, [event.card.id]: event.history },
      };
    }
    case "sample": {
      const cards = state.cards.map((card) =>
        card.id === event.id
          ? {
              ...card,
              snapshot: event.snapshot,
              pressure: event.pressure,
              latencyMs: event.latencyMs,
            }
          : card,
      );
      if (event.point === null) return { ...state, cards };
      const since = event.point.sampledAt - HISTORY_WINDOW_MS;
      const previous = (state.history[event.id] ?? []).filter(
        (point) => point.sampledAt > since && point.sampledAt < event.point!.sampledAt,
      );
      return { cards, history: { ...state.history, [event.id]: [...previous, event.point] } };
    }
  }
}

export interface LinkedMachines {
  readonly environmentId: EnvironmentId;
  readonly label: string;
  /** Null until the link answers. The last known ones while `error` says why it stopped. */
  readonly machines: MachinesState | null;
  readonly error: string | null;
}

function applyLinkedMachinesEvent(
  links: ReadonlyArray<LinkedMachines>,
  event: LinkedMachinesStreamEvent,
): ReadonlyArray<LinkedMachines> {
  switch (event.type) {
    case "links":
      return event.links.map(
        (link) =>
          links.find((known) => known.environmentId === link.environmentId) ?? {
            ...link,
            machines: null,
            error: null,
          },
      );
    case "machines":
      return links.map((link) =>
        link.environmentId === event.environmentId
          ? { ...link, machines: applyMachinesEvent(link.machines, event.event), error: null }
          : link,
      );
    case "unreachable":
      return links.map((link) =>
        link.environmentId === event.environmentId ? { ...link, error: event.message } : link,
      );
  }
}

/** An environment this client reaches, with what its server reports. */
export interface MachineSource {
  readonly environmentId: EnvironmentId;
  readonly label: string;
  readonly connected: boolean;
  /** Connected again, but `machines` and `linked` are still from before. */
  readonly stale: boolean;
  readonly machines: MachinesState | null;
  readonly linked: ReadonlyArray<LinkedMachines>;
}

export interface MachineEntry {
  /** Stable across sources, for list keys and navigation. */
  readonly key: string;
  readonly kind: "environment" | "ssh";
  readonly label: string;
  /** The environment whose server reports the card: the machine itself for an environment. */
  readonly environmentId: EnvironmentId;
  /** The connected environment it was relayed through, or null when this client reaches it. */
  readonly via: { readonly environmentId: EnvironmentId; readonly label: string } | null;
  /** False while nothing live comes from it, so its card and history are the last known ones. */
  readonly reachable: boolean;
  /** The server that reports it, by name, while that one is not connected. */
  readonly lostServer: string | null;
  readonly error: string | null;
  readonly card: MachineCard | null;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
}

/** `Vaibhav’s-MacBook-Air.local` and the label `Vaibhav’s MacBook Air` name the same machine. */
function machineName(name: string | null | undefined): string | null {
  const host =
    name
      ?.split(".", 1)[0]
      ?.toLowerCase()
      .replace(/[^a-z0-9]/g, "") ?? "";
  return host === "" ? null : host;
}

const isOnline = (entry: MachineEntry) => entry.reachable && entry.card?.status === "online";

/**
 * One entry per machine across the environments this client reaches and their links. Machines
 * match by hostname (or an environment's label when it has no card), so one reached two ways, or
 * served by two environments, shows once. Direct beats relayed, and a reporting card beats none.
 */
export function mergeMachineSources(sources: ReadonlyArray<MachineSource>): MachineEntry[] {
  const environments: MachineEntry[] = [];
  const environmentIds = new Set<EnvironmentId>();
  const names = new Set<string>();
  const ssh: MachineEntry[] = [];

  const addEnvironment = (
    environmentId: EnvironmentId,
    label: string,
    via: MachineEntry["via"],
    status: Pick<MachineEntry, "reachable" | "lostServer" | "error">,
    machines: MachinesState | null,
  ) => {
    if (environmentIds.has(environmentId)) return;
    environmentIds.add(environmentId);
    const card = machines?.cards.find((candidate) => candidate.id === LOCAL_MACHINE_CARD_ID);
    for (const name of [machineName(label), machineName(card?.hostname)]) {
      if (name !== null) names.add(name);
    }
    environments.push({
      key: `environment:${environmentId}`,
      kind: "environment",
      label,
      environmentId,
      via,
      ...status,
      card: card ?? null,
      history: machines?.history[LOCAL_MACHINE_CARD_ID] ?? NO_HISTORY,
    });
  };

  const collectSsh = (
    environmentId: EnvironmentId,
    via: MachineEntry["via"],
    status: Pick<MachineEntry, "reachable" | "lostServer">,
    machines: MachinesState | null,
  ) => {
    for (const card of machines?.cards ?? []) {
      if (card.kind !== "ssh") continue;
      ssh.push({
        key: `ssh:${environmentId}:${card.id}`,
        kind: "ssh",
        label: card.label,
        environmentId,
        via,
        ...status,
        error: card.error,
        card,
        history: machines?.history[card.id] ?? NO_HISTORY,
      });
    }
  };

  for (const source of sources) {
    addEnvironment(
      source.environmentId,
      source.label,
      null,
      { reachable: source.connected && !source.stale, lostServer: null, error: null },
      source.machines,
    );
  }
  for (const source of sources) {
    const via = { environmentId: source.environmentId, label: source.label };
    for (const link of source.linked) {
      addEnvironment(
        link.environmentId,
        link.label,
        via,
        {
          reachable:
            source.connected && !source.stale && link.machines !== null && link.error === null,
          lostServer: source.connected ? null : source.label,
          error: link.error,
        },
        link.machines,
      );
    }
  }
  // Environments arrive direct first, so the first live card for a hostname is the one to keep.
  const reporting = new Map<string, MachineEntry>();
  const liveFirst = [...environments].sort(
    (left, right) => Number(right.reachable) - Number(left.reachable),
  );
  for (const entry of liveFirst) {
    if (entry.card === null) continue;
    const name = machineName(entry.card.hostname) ?? entry.key;
    if (!reporting.has(name)) reporting.set(name, entry);
  }
  const kept = new Set(reporting.values());
  const reportingNames = new Set<string>();
  for (const entry of kept) {
    for (const name of [machineName(entry.label), machineName(entry.card?.hostname)]) {
      if (name !== null) reportingNames.add(name);
    }
  }
  const silentNames = new Set<string>();
  const entries = environments.filter((entry) => {
    if (entry.card !== null) return kept.has(entry);
    const name = machineName(entry.label);
    if (name === null) return true;
    if (reportingNames.has(name) || silentNames.has(name)) return false;
    silentNames.add(name);
    return true;
  });

  // All direct ones first: only those can be removed.
  for (const source of sources) {
    const status = {
      reachable: source.connected && !source.stale,
      lostServer: source.connected ? null : source.label,
    };
    collectSsh(source.environmentId, null, status, source.machines);
  }
  for (const source of sources) {
    const via = { environmentId: source.environmentId, label: source.label };
    for (const link of source.linked) {
      const lostLink = link.error === null ? null : link.label;
      const status = {
        reachable: source.connected && !source.stale && lostLink === null,
        lostServer: source.connected ? lostLink : source.label,
      };
      collectSsh(link.environmentId, via, status, link.machines);
    }
  }

  const chosen = new Map<string, MachineEntry>();
  for (const entry of ssh) {
    const name = machineName(entry.card?.hostname) ?? entry.key;
    if (names.has(name)) continue;
    const held = chosen.get(name);
    if (held === undefined || (isOnline(entry) && !isOnline(held))) chosen.set(name, entry);
  }
  return [...entries, ...chosen.values()];
}

export function createMachinesEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  return {
    state: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:machines:state",
      tag: WS_METHODS.subscribeMachines,
      // Leaving the page lets the server stop its SSH connections.
      idleTtlMs: 0,
      transform: (stream) =>
        stream.pipe(
          Stream.scan((): MachinesState | null => null, applyMachinesEvent),
          Stream.filter((state): state is MachinesState => state !== null),
        ),
    }),
    linked: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:machines:linked",
      tag: WS_METHODS.subscribeLinkedMachines,
      idleTtlMs: 0,
      transform: (stream) =>
        stream.pipe(Stream.scan((): ReadonlyArray<LinkedMachines> => [], applyLinkedMachinesEvent)),
    }),
    add: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:add",
      tag: WS_METHODS.machinesAdd,
    }),
    remove: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:remove",
      tag: WS_METHODS.machinesRemove,
    }),
    refresh: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:refresh",
      tag: WS_METHODS.machinesRefresh,
    }),
    action: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:machines:action",
      tag: WS_METHODS.machinesAction,
    }),
  };
}

/**
 * A card made from the server's own sample, for an environment without a machine agent. The
 * server measures no processes, services or worktrees, so those stay empty.
 */
function machineCardFromHostResources(
  label: string,
  sample: HostResourcesSnapshot,
  pressure: HostPressure | undefined,
): MachineCard {
  const { diskFreeBytes: freeBytes, diskTotalBytes: totalBytes } = sample;
  return {
    id: LOCAL_MACHINE_CARD_ID,
    kind: "local",
    label,
    status: "online",
    error: null,
    agentVersion: null,
    osName: sample.osName ?? null,
    kernel: null,
    t3Version: null,
    snapshot: {
      sampledAt: sample.sampledAt,
      uptimeSeconds: sample.uptimeSeconds ?? 0,
      cpu: {
        count: sample.cpuCount,
        utilization: sample.cpuUtilization,
        utilization1m: null,
        loadAverage: null,
        pressureSome60: null,
      },
      memory: {
        totalBytes: sample.totalMemoryBytes,
        availableBytes: sample.availableMemoryBytes,
        swapTotalBytes: 0,
        swapUsedBytes: 0,
        zramUsedBytes: null,
        pressureSome10: null,
        pressureFull10: null,
        darwinPressureLevel: null,
      },
      ioPressureFull60: null,
      // An older server measures only the volume that holds T3 Code's data.
      disks:
        sample.disks ??
        (freeBytes != null && totalBytes != null
          ? [{ mount: "/", freeBytes, totalBytes, isT3Storage: true }]
          : []),
      cpuTemperatureCelsius: sample.cpuTemperatureCelsius ?? null,
      fansRpm: null,
      thermalThrottled: null,
      battery: null,
      topByCpu: [],
      topByMemory: [],
    },
    slow: null,
    pressure: pressure ?? null,
    threads: [],
    latencyMs: null,
    tailscale: null,
  };
}

/**
 * The verdict on an environment's own machine from the server's sample alone, for a place that
 * shows one machine and reads no machine list.
 */
export function hostResourcesHealth(input: {
  readonly environmentId: EnvironmentId;
  readonly connection: EnvironmentPresentation["connection"];
  readonly sample: HostResourcesSnapshot;
  readonly hostPressure: HostPressure | undefined;
  readonly previous: MachineHealth | null;
}): MachineHealth {
  const { environmentId, connection, sample, hostPressure, previous } = input;
  const card = machineCardFromHostResources("", sample, hostPressure);
  return machineHealth(
    {
      key: `environment:${environmentId}`,
      kind: "environment",
      label: card.label,
      environmentId,
      via: null,
      reachable: true,
      lostServer: null,
      error: null,
      card,
      history: NO_HISTORY,
    },
    previous,
    { connection, hostPressure },
  );
}

/** The server keeps no history for a machine without an agent, so the samples seen here make it. */
function historyWithSample(
  history: ReadonlyArray<MachineHistoryPoint>,
  sample: HostResourcesSnapshot,
): ReadonlyArray<MachineHistoryPoint> {
  if (sample.sampledAt <= (history.at(-1)?.sampledAt ?? 0)) return history;
  const since = sample.sampledAt - HISTORY_WINDOW_MS;
  return [
    ...history.filter((point) => point.sampledAt > since),
    {
      sampledAt: sample.sampledAt,
      cpuUtilization: sample.cpuUtilization,
      memoryUsedBytes: Math.max(0, sample.totalMemoryBytes - sample.availableMemoryBytes),
    },
  ];
}

export interface MachineListEntry extends MachineEntry {
  readonly machineKind: EnvironmentMachineKind;
  readonly health: MachineHealth;
}

export interface MachinesView {
  readonly ready: boolean;
  readonly entries: ReadonlyArray<MachineListEntry>;
  /** The same entries, for the list. */
  readonly groups: MachineGroups<MachineListEntry>;
}

export const NO_MACHINES: MachinesView = {
  ready: false,
  entries: [],
  groups: { attention: [], healthy: [], silent: [] },
};

interface JudgedMachine {
  readonly entry: MachineListEntry;
  /** What the verdict was made from besides the entry. */
  readonly connection: EnvironmentPresentation["connection"] | undefined;
  readonly hostPressure: HostPressure | undefined;
  readonly sample: HostResourcesSnapshot | null;
  /** When its readings last arrived, on this client's clock. */
  readonly seenAt: number;
}

/** A link that has not answered since the connection came back keeps what it last said. */
function linkedMachines(
  result: AsyncResult.AsyncResult<ReadonlyArray<LinkedMachines>, unknown> | null,
  last: ReadonlyArray<LinkedMachines>,
): ReadonlyArray<LinkedMachines> {
  if (result === null || AsyncResult.isInitial(result)) return last;
  if (!AsyncResult.isSuccess(result)) return [];
  return result.value.map((link) => {
    if (link.machines !== null) return link;
    const known = last.find((candidate) => candidate.environmentId === link.environmentId);
    return { ...link, machines: known?.machines ?? null };
  });
}

/** A dropped connection is often back within seconds, so until then the last readings stay. */
const RECONNECT_GRACE_MS = 20_000;

/**
 * Every machine once, with its verdict, across the enabled environments. Reading it subscribes to
 * each connected one. An entry keeps its identity until its own machine changes, so a sample from
 * one machine re-renders only that machine.
 */
export function createMachinesViewAtom<R, E>(input: {
  readonly label: string;
  readonly machines: Pick<
    ReturnType<typeof createMachinesEnvironmentAtoms<R, E>>,
    "state" | "linked"
  >;
  readonly catalogValueAtom: Atom.Atom<EnvironmentCatalogState>;
  readonly presentationsAtom: Atom.Atom<ReadonlyMap<EnvironmentId, EnvironmentPresentation>>;
  /** Where the presentations leave it out of the server config. */
  readonly hostPressureAtom?: Atom.Atom<ReadonlyMap<EnvironmentId, HostPressure>>;
  /** The server's own sample, read only where no machine agent reports. */
  readonly hostResources: (target: {
    readonly environmentId: EnvironmentId;
    readonly input: Record<string, never>;
  }) => Atom.Atom<AsyncResult.AsyncResult<HostResourcesSnapshot, unknown>>;
}) {
  // Kept while nothing reads the atom, so reopening the page starts from the last verdicts.
  let judged: ReadonlyMap<string, JudgedMachine> = new Map();
  const answers = new Map<
    EnvironmentId,
    Pick<MachineSource, "machines" | "linked"> & { readonly at: number }
  >();
  return Atom.make((get): MachinesView => {
    // oxlint-disable-next-line effecttsgo/global-date -- an atom reads synchronously, and the grace is wall-clock time
    const now = Date.now();
    let recheckAt = Infinity;
    const isRecent = (at: number) => {
      const until = at + RECONNECT_GRACE_MS;
      if (now >= until) return false;
      recheckAt = Math.min(recheckAt, until);
      return true;
    };
    const presentations = get(input.presentationsAtom);
    const hostPressures = input.hostPressureAtom ? get(input.hostPressureAtom) : null;
    const answered = new Set<EnvironmentId>();
    const sources: MachineSource[] = [];
    for (const [environmentId, presentation] of presentations) {
      if (!presentation.entry.enabled) continue;
      const connected = presentation.connection.phase === "connected";
      const key = { environmentId, input: {} };
      const machines = connected ? get(input.machines.state(key)) : null;
      // An older server has no linked stream; it then relays no machines.
      const linked = connected ? get(input.machines.linked(key)) : null;
      const live = machines !== null && !AsyncResult.isInitial(machines);
      if (live) {
        answered.add(environmentId);
        answers.set(environmentId, {
          at: now,
          machines: AsyncResult.isSuccess(machines) ? machines.value : null,
          linked: linkedMachines(linked, answers.get(environmentId)?.linked ?? []),
        });
      }
      const known = answers.get(environmentId);
      const recent = !live && known !== undefined && isRecent(known.at);
      sources.push({
        environmentId,
        label: presentation.entry.target.label,
        connected: connected || recent,
        stale: !live && !recent && known !== undefined,
        machines: known?.machines ?? null,
        linked: known?.linked ?? [],
      });
    }
    // Connected environments first: they report their own machines and relay the rest.
    sources.sort(
      (left, right) =>
        Number(right.connected) - Number(left.connected) || left.label.localeCompare(right.label),
    );
    const next = new Map<string, JudgedMachine>();
    for (const reported of mergeMachineSources(sources)) {
      const { environmentId } = reported;
      const direct = reported.kind === "environment" && reported.via === null;
      const presentation = direct ? presentations.get(environmentId) : undefined;
      const connection = presentation?.connection;
      const hostPressure =
        direct && hostPressures !== null
          ? hostPressures.get(environmentId)
          : presentation?.serverConfig?.hostPressure;
      const held = judged.get(reported.key);
      const silent = reported.reachable && machineSnapshot(reported) === null;
      const result =
        direct && silent && answered.has(environmentId)
          ? get(input.hostResources({ environmentId, input: {} }))
          : null;
      const sample = result !== null && AsyncResult.isSuccess(result) ? result.value : null;
      // A server that just restarted reports its machines before it has reached them again.
      const settling =
        silent &&
        sample === null &&
        ((direct && (result === null || AsyncResult.isInitial(result))) ||
          reported.card?.status === "online" ||
          (reported.card?.status === "connecting" && reported.card.error === null));
      const merged =
        settling &&
        held !== undefined &&
        machineSnapshot(held.entry) !== null &&
        isRecent(held.seenAt)
          ? { ...reported, card: held.entry.card, history: held.entry.history }
          : reported;
      const machineKind =
        presentation === undefined
          ? "server"
          : resolveEnvironmentMachineKind(presentation.serverConfig);
      if (
        held !== undefined &&
        held.connection === connection &&
        held.hostPressure === hostPressure &&
        held.sample === sample &&
        held.entry.machineKind === machineKind &&
        held.entry.label === merged.label &&
        held.entry.via?.label === merged.via?.label &&
        held.entry.reachable === merged.reachable &&
        held.entry.lostServer === merged.lostServer &&
        held.entry.error === merged.error &&
        (sample !== null ||
          (held.entry.card === merged.card && held.entry.history === merged.history))
      ) {
        next.set(merged.key, held);
        continue;
      }
      const entry =
        sample === null
          ? merged
          : {
              ...merged,
              card: machineCardFromHostResources(merged.label, sample, hostPressure),
              history: historyWithSample(held?.entry.history ?? NO_HISTORY, sample),
            };
      const health = machineHealth(
        entry,
        held?.entry.health ?? null,
        connection === undefined ? null : { connection, hostPressure },
      );
      next.set(merged.key, {
        entry: { ...entry, machineKind, health },
        connection,
        hostPressure,
        sample,
        seenAt:
          held !== undefined &&
          machineSnapshot(held.entry)?.sampledAt === machineSnapshot(entry)?.sampledAt
            ? held.seenAt
            : now,
      });
    }
    judged = next;
    if (recheckAt !== Infinity) {
      // oxlint-disable-next-line effecttsgo/global-timers -- wakes this atom, which has no Effect runtime of its own
      const timer = setTimeout(() => get.refreshSelf(), recheckAt - now);
      get.addFinalizer(() => clearTimeout(timer));
    }
    const entries = Array.from(next.values(), (machine) => machine.entry);
    const previous = Option.getOrNull(get.self<MachinesView>());
    return {
      ready: get(input.catalogValueAtom).isReady,
      entries,
      groups: groupMachines(entries, previous?.groups),
    };
  }).pipe(Atom.withLabel(input.label));
}

/**
 * Runs a fix's actions in turn and returns the first failure when none succeeded. A group's
 * processes can exit on their own, which is no error while another one was ended.
 */
export async function runMachineActions<E>(
  actions: ReadonlyArray<MachineAction>,
  run: (action: MachineAction) => Promise<AsyncResult.AsyncResult<unknown, E>>,
): Promise<{ readonly succeeded: boolean; readonly error: E | null }> {
  let error: E | null = null;
  let succeeded = false;
  for (const action of actions) {
    const result = await run(action);
    if (AsyncResult.isSuccess(result)) succeeded = true;
    else if (AsyncResult.isFailure(result)) {
      const failure = Cause.findErrorOption(result.cause);
      if (failure._tag === "Some") error ??= failure.value;
    }
  }
  return { succeeded, error: succeeded ? null : error };
}
