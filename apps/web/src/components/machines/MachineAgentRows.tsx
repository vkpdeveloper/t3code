import type {
  HostResourcesSnapshot,
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts";
import { T, useGT } from "gt-react";

import { formatBytes } from "../../lib/formatBytes";
import { MachineLoadRows } from "../chat/ThreadDetailsMachineLoad";
import { percentOf } from "../chat/ThreadDetailsMachineLoad.logic";
import { UsageRow } from "../chat/ThreadDetailsUsage";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";

const GRAPH_WINDOW_MS = 15 * 60_000;

/** The agent's sample in the shape the shared load rows read; CPU is the one-minute average. */
function hostResourcesFromAgent(
  snapshot: MachineSnapshot,
  osName: string | null,
): HostResourcesSnapshot {
  return {
    sampledAt: snapshot.sampledAt,
    cpuUtilization: snapshot.cpu.utilization1m ?? snapshot.cpu.utilization,
    cpuCount: snapshot.cpu.count,
    availableMemoryBytes: snapshot.memory.availableBytes,
    totalMemoryBytes: snapshot.memory.totalBytes,
    disks: snapshot.disks,
    cpuTemperatureCelsius: snapshot.cpuTemperatureCelsius,
    uptimeSeconds: snapshot.uptimeSeconds,
    ...(osName === null ? {} : { osName }),
  };
}

/** CPU over the last 15 minutes, one point per 30 s. */
function CpuGraph({ points }: { readonly points: ReadonlyArray<MachineHistoryPoint> }) {
  const gt = useGT();
  const end = points.at(-1)?.sampledAt ?? 0;
  const recent = points.filter(
    (point) => point.cpuUtilization !== null && point.sampledAt >= end - GRAPH_WINDOW_MS,
  );
  if (recent.length < 2) return null;
  const line = recent
    .map((point) => {
      const x = ((point.sampledAt - (end - GRAPH_WINDOW_MS)) / GRAPH_WINDOW_MS) * 100;
      const y = 24 - Math.min(1, Math.max(0, point.cpuUtilization ?? 0)) * 22;
      return `${x.toFixed(2)},${y.toFixed(2)}`;
    })
    .join(" ");
  return (
    <div className="col-span-3 px-2.5 pb-1">
      <svg
        role="img"
        aria-label={gt`CPU over the last 15 minutes`}
        viewBox="0 0 100 25"
        preserveAspectRatio="none"
        className="block h-8 w-full text-muted-foreground"
      >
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

function ProcessList({
  title,
  groups,
  value,
}: {
  readonly title: string;
  readonly groups: ReadonlyArray<MachineProcessGroup>;
  readonly value: (group: MachineProcessGroup) => string;
}) {
  if (groups.length === 0) return null;
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <h3 className="text-muted-foreground">{title}</h3>
      <ul className="flex flex-col gap-0.5">
        {groups.map((group) => (
          <li key={group.name} className="flex min-w-0 items-baseline gap-2">
            <SharedTooltipTrigger
              render={<span className="min-w-0 flex-1 truncate">{group.name}</span>}
              label={group.name}
            />
            {group.count > 1 ? (
              <span className="shrink-0 text-muted-foreground tabular-nums">×{group.count}</span>
            ) : null}
            <span className="shrink-0 tabular-nums">{value(group)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Load rows, the CPU graph and swap for a card whose agent reports. */
export function MachineAgentLoad({
  card,
  snapshot,
  history,
}: {
  readonly card: MachineCard;
  readonly snapshot: MachineSnapshot;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
}) {
  const gt = useGT();
  const { memory } = snapshot;
  const temperature = snapshot.cpuTemperatureCelsius;
  return (
    <div className="-mx-2.5 grid grid-cols-[auto_minmax(3rem,1fr)_auto] gap-x-3 text-xs">
      <MachineLoadRows
        snapshot={hostResourcesFromAgent(snapshot, card.osName)}
        pressure={card.pressure ?? undefined}
        afterCpu={<CpuGraph points={history} />}
      />
      {memory.swapTotalBytes > 0 ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Swap`}
          fill={percentOf(memory.swapUsedBytes / memory.swapTotalBytes)}
          tone={null}
          muted
          value={`${formatBytes(memory.swapUsedBytes)} / ${formatBytes(memory.swapTotalBytes)}`}
          tooltip={
            <span className="text-foreground">
              {memory.zramUsedBytes === null
                ? gt`Memory moved out to disk`
                : gt`Compressed in memory: ${{ size: formatBytes(memory.zramUsedBytes) }}`}
            </span>
          }
        />
      ) : null}
      {temperature !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Temperature`}
          // A CPU near 100 °C is throttling; the bar reads against that ceiling.
          fill={Math.min(100, temperature)}
          tone={temperature >= 90 ? "error" : temperature >= 80 ? "warning" : null}
          muted
          value={`${temperature} °C`}
          tooltip={<span className="text-foreground">{gt`Hottest CPU sensor`}</span>}
        />
      ) : null}
    </div>
  );
}

export function MachineTopProcesses({ snapshot }: { readonly snapshot: MachineSnapshot }) {
  const gt = useGT();
  if (snapshot.topByCpu.length === 0 && snapshot.topByMemory.length === 0) return null;
  return (
    <div className="@container/processes border-t border-border/60 pt-3 text-xs">
      <div className="grid gap-3 @md/processes:grid-cols-2">
        <ProcessList
          title={gt`Top CPU`}
          groups={snapshot.topByCpu}
          // Share of one core, as top and Activity Monitor show it.
          value={(group) => `${Math.round(group.cpuCores * 100)}%`}
        />
        <ProcessList
          title={gt`Top memory`}
          groups={snapshot.topByMemory}
          value={(group) => formatBytes(group.memoryBytes)}
        />
      </div>
    </div>
  );
}

export function MachineAgentStatus({ card }: { readonly card: MachineCard }) {
  if (card.status === "installing") return <T>Installing the machine agent…</T>;
  if (card.status === "connecting") return <T>Connecting…</T>;
  return card.error ?? <T>Offline</T>;
}
