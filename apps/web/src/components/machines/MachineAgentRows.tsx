import { percentOf } from "@t3tools/client-runtime/host-storage";
import type {
  MachineBattery,
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts/machineAgent";
import type { HostResourcesSnapshot } from "@t3tools/contracts/resourceTelemetry";
import { T, useGT } from "gt-react";
import { Fragment, type ReactNode } from "react";

import { formatBytes } from "../../lib/formatBytes";
import { cn } from "../../lib/utils";
import { MachineLoadRows } from "../chat/ThreadDetailsMachineLoad";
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

/** CPU over the last 15 minutes, drawn from the samples the card already holds. */
function CpuSparkline({
  points,
  className,
}: {
  readonly points: ReadonlyArray<Pick<MachineHistoryPoint, "sampledAt" | "cpuUtilization">>;
  readonly className?: string;
}) {
  const gt = useGT();
  const end = points.at(-1)?.sampledAt ?? 0;
  const recent = points.filter(
    (point) => point.cpuUtilization !== null && point.sampledAt >= end - GRAPH_WINDOW_MS,
  );
  if (recent.length < 2) return null;
  const coordinates = recent.map((point) => {
    const x = ((point.sampledAt - (end - GRAPH_WINDOW_MS)) / GRAPH_WINDOW_MS) * 100;
    const y = 27 - Math.min(1, Math.max(0, point.cpuUtilization ?? 0)) * 25;
    return `${x.toFixed(2)},${y.toFixed(2)}`;
  });
  const line = coordinates.join(" ");
  const firstX = coordinates[0]!.split(",")[0];
  return (
    <svg
      role="img"
      aria-label={gt`CPU over the last 15 minutes`}
      viewBox="0 0 100 28"
      preserveAspectRatio="none"
      className={cn("block h-7 w-full text-primary", className)}
    >
      <polygon points={`${line} 100,28 ${firstX},28`} fill="currentColor" opacity="0.08" />
      <polyline
        points={line}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.25"
        vectorEffect="non-scaling-stroke"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function CpuGraph({
  points,
}: {
  readonly points: ReadonlyArray<Pick<MachineHistoryPoint, "sampledAt" | "cpuUtilization">>;
}) {
  return (
    <div className="col-span-3 px-2.5 pb-1 empty:hidden">
      <CpuSparkline points={points} />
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
      <h3 className="text-muted-foreground/80">{title}</h3>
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

function BatteryTooltip({ battery }: { readonly battery: MachineBattery }) {
  const gt = useGT();
  const lines = [
    battery.onPower ? gt`On power` : gt`On battery`,
    battery.healthPercent === null ? null : gt`Health: ${{ percent: battery.healthPercent }}%`,
    battery.chargeLimitPercent === null
      ? null
      : gt`Charges to ${{ percent: battery.chargeLimitPercent }}%`,
  ].filter((line) => line !== null);
  return (
    <span className="flex flex-col text-foreground">
      {lines.map((line) => (
        <span key={line}>{line}</span>
      ))}
    </span>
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
  const { memory, battery } = snapshot;
  const temperature = snapshot.cpuTemperatureCelsius;
  const fans = snapshot.fansRpm;
  const throttled = snapshot.thermalThrottled === true;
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
          tone={temperature >= 90 ? "error" : temperature >= 80 || throttled ? "warning" : null}
          muted
          value={`${temperature} °C`}
          tooltip={
            <span className="text-foreground">
              {throttled ? gt`Heat is slowing the CPU` : gt`Hottest CPU sensor`}
            </span>
          }
        />
      ) : throttled ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Heat`}
          fill={null}
          tone="warning"
          value={gt`Slowing the CPU`}
          tooltip={<span className="text-foreground">{gt`Heat is slowing the CPU`}</span>}
        />
      ) : null}
      {fans !== null && fans.length > 0 ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Fans`}
          fill={null}
          tone={null}
          value={gt`${{ speed: fans.map((rpm) => rpm.toLocaleString()).join(", ") }} rpm`}
          tooltip={<span className="text-foreground">{gt`Fan speed`}</span>}
        />
      ) : null}
      {battery !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Battery`}
          fill={battery.percent}
          tone={
            battery.onPower
              ? null
              : battery.percent <= 10
                ? "error"
                : battery.percent <= 20
                  ? "warning"
                  : null
          }
          muted
          value={
            battery.charging
              ? gt`${{ percent: battery.percent }}%, charging`
              : `${battery.percent}%`
          }
          tooltip={<BatteryTooltip battery={battery} />}
        />
      ) : null}
    </div>
  );
}

export function MachineTopProcesses({ snapshot }: { readonly snapshot: MachineSnapshot }) {
  const gt = useGT();
  if (snapshot.topByCpu.length === 0 && snapshot.topByMemory.length === 0) return null;
  return (
    <div className="@container/processes border-t border-hairline pt-3 text-xs">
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

const unitName = (unit: string) => unit.replace(/\.service$/, "");

interface DetailRow {
  readonly key: string;
  readonly label: string;
  readonly value: ReactNode;
}

/** The agent's slower facts, each shown only when the machine reports it. */
export function useMachineDetailRows(card: MachineCard): ReadonlyArray<DetailRow> {
  const gt = useGT();
  const slow = card.slow;
  const rows: DetailRow[] = [];

  const failed = slow?.services?.failedUnits ?? [];
  const watched = slow?.services?.watched ?? [];
  if (failed.length > 0 || watched.length > 0) {
    rows.push({
      key: "services",
      label: gt`Services`,
      value: (
        <span className="flex min-w-0 flex-col">
          {failed.map((unit) => (
            <span
              key={`failed:${unit}`}
              className="[overflow-wrap:anywhere] text-warning-foreground"
            >
              {gt`${{ unit: unitName(unit) }} failed`}
            </span>
          ))}
          {watched
            .filter((service) => !failed.includes(service.unit))
            .map((service) => (
              <span
                key={`${service.scope}:${service.unit}`}
                className={cn(
                  "[overflow-wrap:anywhere]",
                  service.state !== "active" && "text-warning-foreground",
                )}
              >
                {`${unitName(service.unit)} ${service.state}`}
              </span>
            ))}
        </span>
      ),
    });
  }

  const containers = slow?.containers ?? [];
  if (containers.length > 0) {
    const running = containers.filter((container) => container.state === "running").length;
    rows.push({
      key: "containers",
      label: gt`Containers`,
      value: (
        <SharedTooltipTrigger
          render={
            <span className="truncate">
              {running === containers.length
                ? gt`${{ count: running }} running`
                : gt`${{ running }} of ${{ count: containers.length }} running`}
            </span>
          }
          label={containers.map((container) => `${container.name}: ${container.state}`).join("\n")}
          className="whitespace-pre-wrap"
        />
      ),
    });
  }

  const devServers = slow?.devServers ?? [];
  if (devServers.length > 0) {
    rows.push({
      key: "devServers",
      label: gt`Dev servers`,
      value: (
        <SharedTooltipTrigger
          render={
            <span className="truncate">{devServers.map((server) => server.name).join(", ")}</span>
          }
          label={devServers.map((server) => server.url).join("\n")}
          className="whitespace-pre-wrap"
        />
      ),
    });
  }

  if (slow?.pendingUpdates != null && slow.pendingUpdates > 0) {
    rows.push({
      key: "updates",
      label: gt`Updates`,
      value: gt`${{ count: slow.pendingUpdates }} available`,
    });
  }

  if (card.tailscale !== null) {
    rows.push({
      key: "tailscale",
      label: gt`Tailscale`,
      value: card.tailscale.direct
        ? gt`Direct`
        : card.tailscale.relay === null
          ? gt`Relayed`
          : gt`Relayed via ${{ region: card.tailscale.relay }}`,
    });
  }

  const versions = [
    card.t3Version === null ? null : gt`T3 Code ${{ version: card.t3Version }}`,
    card.agentVersion === null ? null : gt`Agent ${{ version: card.agentVersion }}`,
    card.kernel === null || card.kernel === "" ? null : gt`Kernel ${{ version: card.kernel }}`,
  ].filter((version) => version !== null);
  if (versions.length > 0) {
    rows.push({
      key: "versions",
      label: gt`Versions`,
      value: (
        <SharedTooltipTrigger
          render={<span className="truncate">{versions.join(" · ")}</span>}
          label={versions.join("\n")}
          className="whitespace-pre-wrap"
        />
      ),
    });
  }
  return rows;
}

export function MachineDetailRows({ rows }: { readonly rows: ReadonlyArray<DetailRow> }) {
  return rows.map((row) => (
    <Fragment key={row.key}>
      <dt className="self-start text-muted-foreground">{row.label}</dt>
      <dd className="flex min-w-0">{row.value}</dd>
    </Fragment>
  ));
}
