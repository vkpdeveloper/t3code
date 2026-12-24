import {
  cpuFraction,
  machineBytes,
  machineDiskLevel,
  type MachineHealth,
  machineProblemLevel,
  type MachineProblemLevel,
  machineSnapshot,
  memoryFraction,
  memoryUsedBytes,
  percentOf,
} from "@t3tools/client-runtime/machine-presentation";
import type { MachineListEntry } from "@t3tools/client-runtime/state/machines";
import type { MachineHistoryPoint, MachineSnapshot } from "@t3tools/contracts/machineAgent";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { useGT, useMessages } from "gt-react";
import { Fragment } from "react";
import { cn } from "../../lib/utils";
import { UsageRow } from "../chat/ThreadDetailsUsage";
import { LEVEL_TEXT_CLASS, levelTone } from "./MachineLevel";

const HISTORY_WINDOW_MS = 60 * 60_000;

/** Every reading of a machine, each coloured only when the verdict names it. */
export function MachineLoad({
  snapshot,
  health,
}: {
  readonly snapshot: MachineSnapshot;
  readonly health: MachineHealth;
}) {
  const gt = useGT();
  const { memory, battery } = snapshot;
  const cpu = cpuFraction(snapshot);
  const memoryUsed = memoryFraction(snapshot);
  const temperature = snapshot.cpuTemperatureCelsius;
  return (
    <div className="-mx-2.5 grid grid-cols-[auto_minmax(3rem,1fr)_auto] gap-x-3 text-xs">
      <UsageRow
        label={gt({ context: "machine load row label" })`CPU`}
        fill={cpu === null ? null : percentOf(cpu)}
        tone={levelTone(machineProblemLevel(health, "cpu"))}
        muted
        value={
          cpu === null
            ? gt`${{ count: snapshot.cpu.count }} cores`
            : gt`${{ percent: percentOf(cpu) }}% of ${{ count: snapshot.cpu.count }} cores`
        }
        tooltip={
          <span className="text-foreground">
            {snapshot.cpu.utilization1m === null
              ? gt`Over the last few seconds`
              : gt`Average over the last minute`}
          </span>
        }
      />
      <UsageRow
        label={gt({ context: "machine load row label" })`Memory`}
        fill={memoryUsed === null ? null : percentOf(memoryUsed)}
        tone={levelTone(machineProblemLevel(health, "memory"))}
        muted
        value={`${machineBytes(memoryUsedBytes(snapshot))} / ${machineBytes(memory.totalBytes)}`}
        tooltip={
          <span className="text-foreground">
            {gt`${{ available: machineBytes(memory.availableBytes) }} available`}
          </span>
        }
      />
      {memory.swapTotalBytes > 0 ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Swap`}
          fill={percentOf(memory.swapUsedBytes / memory.swapTotalBytes)}
          tone={levelTone(machineProblemLevel(health, "swap"))}
          muted
          value={`${machineBytes(memory.swapUsedBytes)} / ${machineBytes(memory.swapTotalBytes)}`}
          tooltip={
            <span className="text-foreground">
              {memory.zramUsedBytes === null
                ? gt`Memory moved out to disk`
                : gt`Compressed in memory: ${{ size: machineBytes(memory.zramUsedBytes) }}`}
            </span>
          }
        />
      ) : null}
      {snapshot.disks.map((disk) => (
        <UsageRow
          key={disk.mount}
          label={disk.label ?? disk.mount}
          fill={disk.totalBytes > 0 ? percentOf(1 - disk.freeBytes / disk.totalBytes) : null}
          tone={levelTone(machineDiskLevel(health, disk.mount))}
          muted
          value={gt`${{ size: machineBytes(disk.freeBytes) }} free of ${{ total: machineBytes(disk.totalBytes) }}`}
          tooltip={<span className="text-foreground">{disk.mount}</span>}
        />
      ))}
      {temperature !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Temperature`}
          // A CPU near 100 °C is throttling; the bar reads against that ceiling.
          fill={Math.min(100, temperature)}
          tone={levelTone(machineProblemLevel(health, "heat"))}
          muted
          value={`${temperature} °C`}
          tooltip={<span className="text-foreground">{gt`Hottest CPU sensor`}</span>}
        />
      ) : null}
      {battery !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Battery`}
          fill={battery.percent}
          tone={levelTone(machineProblemLevel(health, "battery"))}
          muted
          value={
            battery.charging
              ? gt`${{ percent: battery.percent }}%, charging`
              : `${battery.percent}%`
          }
          tooltip={
            <span className="text-foreground">
              {battery.onPower ? gt`On power` : gt`On battery`}
            </span>
          }
        />
      ) : null}
    </div>
  );
}

function Sparkline(props: {
  readonly label: string;
  readonly level: MachineProblemLevel | null;
  readonly since: number;
  readonly points: ReadonlyArray<{ readonly at: number; readonly value: number }>;
}) {
  const gt = useGT();
  const { label, level, points } = props;
  if (points.length < 2) return null;
  const peak = percentOf(Math.max(...points.map((point) => point.value)));
  const coordinates = points.map((point) => {
    const x = ((point.at - props.since) / HISTORY_WINDOW_MS) * 100;
    const y = 39 - Math.min(1, Math.max(0, point.value)) * 37;
    return [x.toFixed(2), y.toFixed(2)] as const;
  });
  const line = coordinates.map((point) => point.join(",")).join(" ");
  return (
    <div className="flex min-w-0 flex-col gap-1.5 text-xs">
      <div className="flex justify-between gap-3">
        <span>{label}</span>
        <span className="text-muted-foreground tabular-nums">{gt`Peak ${{ percent: peak }}%`}</span>
      </div>
      <svg
        aria-hidden
        viewBox="0 0 100 40"
        preserveAspectRatio="none"
        className={cn(
          "block h-10 w-full",
          level === null ? "text-primary" : LEVEL_TEXT_CLASS[level],
        )}
      >
        <polygon
          points={`${line} ${coordinates.at(-1)![0]},40 ${coordinates[0]![0]},40`}
          fill="currentColor"
          opacity="0.08"
        />
        <polyline
          points={line}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.25"
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
        />
      </svg>
    </div>
  );
}

/** The last hour of CPU and memory; null until there are two samples to join. */
export function machineHistory(
  snapshot: MachineSnapshot,
  history: ReadonlyArray<MachineHistoryPoint>,
) {
  // Compared with the agent's own clock, never this device's.
  const since = snapshot.sampledAt - HISTORY_WINDOW_MS;
  const points = history.filter((point) => point.sampledAt >= since);
  return points.length < 2 ? null : { since, points };
}

export function MachineHistory({
  snapshot,
  health,
  recent,
}: {
  readonly snapshot: MachineSnapshot;
  readonly health: MachineHealth;
  readonly recent: NonNullable<ReturnType<typeof machineHistory>>;
}) {
  const gt = useGT();
  const { since, points } = recent;
  const totalBytes = snapshot.memory.totalBytes;
  return (
    <div className="grid gap-4 sm:grid-cols-2">
      <Sparkline
        label={gt({ context: "machine load row label" })`CPU`}
        level={machineProblemLevel(health, "cpu")}
        since={since}
        points={points.flatMap((point) =>
          point.cpuUtilization === null
            ? []
            : [{ at: point.sampledAt, value: point.cpuUtilization }],
        )}
      />
      {totalBytes > 0 ? (
        <Sparkline
          label={gt({ context: "machine load row label" })`Memory`}
          level={machineProblemLevel(health, "memory")}
          since={since}
          points={points.map((point) => ({
            at: point.sampledAt,
            value: point.memoryUsedBytes / totalBytes,
          }))}
        />
      ) : null}
    </div>
  );
}

/** What the machine is and how it is reached, each fact only when it is known. */
export function MachineFacts({ entry }: { readonly entry: MachineListEntry }) {
  const gt = useGT();
  const m = useMessages();
  const { card, via } = entry;
  const snapshot = machineSnapshot(entry);
  const battery = snapshot?.battery ?? null;
  const fans = snapshot?.fansRpm ?? [];
  const updates = card?.slow?.pendingUpdates ?? 0;
  const versions = [
    card?.t3Version ? gt`T3 Code ${{ version: card.t3Version }}` : null,
    card?.agentVersion ? gt`Agent ${{ version: card.agentVersion }}` : null,
    card?.kernel ? gt`Kernel ${{ version: card.kernel }}` : null,
  ].filter((version) => version !== null);
  const facts = [
    { key: "system", label: gt`System`, value: card?.osName },
    {
      key: "uptime",
      label: gt({ context: "how long a computer has been running" })`Uptime`,
      value:
        snapshot !== null && snapshot.uptimeSeconds > 0
          ? formatDuration(snapshot.uptimeSeconds * 1000, m)
          : null,
    },
    {
      key: "via",
      label: gt({ context: "the environment a machine is reached through" })`Via`,
      value: via?.label,
    },
    {
      key: "latency",
      label: gt({ context: "network round trip time" })`Latency`,
      value: card?.latencyMs == null ? null : gt`${{ milliseconds: card.latencyMs }} ms`,
    },
    {
      key: "tailscale",
      label: gt`Tailscale`,
      value:
        card?.tailscale == null
          ? null
          : card.tailscale.direct
            ? gt`Direct`
            : card.tailscale.relay === null
              ? gt`Relayed`
              : gt`Relayed via ${{ region: card.tailscale.relay }}`,
    },
    {
      key: "fans",
      label: gt({ context: "machine load row label" })`Fans`,
      value:
        fans.length === 0
          ? null
          : gt`${{ speed: fans.map((rpm) => rpm.toLocaleString()).join(", ") }} rpm`,
    },
    {
      key: "battery",
      label: gt({ context: "machine load row label" })`Battery`,
      value: [
        battery?.healthPercent == null ? null : gt`Health: ${{ percent: battery.healthPercent }}%`,
        battery?.chargeLimitPercent == null
          ? null
          : gt`Charges to ${{ percent: battery.chargeLimitPercent }}%`,
      ]
        .filter((part) => part !== null)
        .join(" · "),
    },
    {
      key: "updates",
      label: gt({ context: "software updates" })`Updates`,
      value: updates > 0 ? gt`${{ count: updates }} available` : null,
    },
    { key: "versions", label: gt`Versions`, value: versions.join(" · ") },
  ].filter((fact) => fact.value);
  if (facts.length === 0) return null;
  return (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-6 gap-y-1.5 border-t border-hairline pt-4 text-xs">
      {facts.map((fact) => (
        <Fragment key={fact.key}>
          <dt className="text-muted-foreground">{fact.label}</dt>
          <dd className="[overflow-wrap:anywhere]">{fact.value}</dd>
        </Fragment>
      ))}
    </dl>
  );
}
