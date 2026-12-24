import { useAtomValue } from "@effect/atom-react";
import {
  type HostStorageSummary,
  percentOf,
  summarizeHostStorage,
} from "@t3tools/client-runtime/host-storage";
import {
  machineDiskLevel,
  type MachineHealth,
  machineProblemLevel,
  type MachineProblemLevel,
} from "@t3tools/client-runtime/machine-presentation";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { HostPressure, HostResourcesSnapshot } from "@t3tools/contracts/resourceTelemetry";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useGT, plural, part } from "gt-react";
import { use, useState } from "react";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { formatBytes } from "../../lib/formatBytes";
import { environmentMachineHealthAtom } from "../../state/machines";
import { environmentHostPressureAtom, environmentPresentations } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { HiddenThreadContext } from "./backgroundThread";
import { ThreadDetailsSection } from "./ThreadDetailsSection";
import { UsageRow } from "./ThreadDetailsUsage";

const IDLE_HOST_RESOURCES_ATOM = Atom.make(
  AsyncResult.initial<HostResourcesSnapshot, never>(),
).pipe(Atom.withLabel("thread-details:machine-load:idle"));
const IDLE_HEALTH_ATOM = Atom.make<MachineHealth | null>(null).pipe(
  Atom.withLabel("thread-details:machine-health:idle"),
);

const toneOf = (level: MachineProblemLevel | null) => (level === "critical" ? "error" : level);

function DiskTooltip({
  storage,
  level,
  pressureFreeBytes,
}: {
  readonly storage: HostStorageSummary;
  readonly level: MachineProblemLevel | null;
  readonly pressureFreeBytes: number | null | undefined;
}) {
  const gt = useGT();
  const primaryFree = formatBytes(storage.primary.freeBytes);
  const primaryTotal = formatBytes(storage.primary.totalBytes);
  const diskCount = storage.disks.length;
  const warningFreeBytes =
    storage.primarySource === "t3"
      ? pressureFreeBytes != null
        ? Math.min(storage.primary.freeBytes, pressureFreeBytes)
        : storage.primary.freeBytes
      : (pressureFreeBytes ?? null);
  const warningFree = warningFreeBytes === null ? null : formatBytes(warningFreeBytes);
  const singleDiskMatchesGauge =
    diskCount === 1 &&
    (storage.primarySource === "disks" ||
      (storage.disks[0]!.totalBytes === storage.primary.totalBytes &&
        storage.disks[0]!.freeBytes === storage.primary.freeBytes));
  const showDiskBreakdown = diskCount > 1 || (diskCount === 1 && !singleDiskMatchesGauge);

  let summaryHeadline: string;
  let summaryDetail: string;
  if (diskCount > 1 && storage.combined !== null) {
    const totalUsed = formatBytes(storage.combined.usedBytes);
    const totalCapacity = formatBytes(storage.combined.totalBytes);
    const totalFree = formatBytes(storage.combined.freeBytes);
    summaryHeadline = gt`${{ free: totalFree }} free across ${plural(
      { count: diskCount },
      {
        one: part`${{ count: diskCount }} disk`,
        other: part`${{ count: diskCount }} disks`,
      },
    )}`;
    summaryDetail = gt`${{ used: totalUsed }} / ${{ total: totalCapacity }} used (${{ percent: storage.combined.usedPercent }}%)`;
  } else if (singleDiskMatchesGauge) {
    summaryHeadline = gt`${{ free: primaryFree }} free of ${{ total: primaryTotal }}`;
    summaryDetail = gt`${{ percent: storage.primary.usedPercent }}% used · 1 disk · ${{ name: storage.disks[0]!.displayName }}`;
  } else {
    summaryHeadline = gt`${{ free: primaryFree }} free of ${{ total: primaryTotal }}`;
    summaryDetail = gt`${{ percent: storage.primary.usedPercent }}% used`;
  }

  return (
    <>
      {level === "critical" ? (
        <>
          <span className="text-error-foreground">
            {warningFree !== null
              ? gt`Almost out of disk space · ${{ free: warningFree }} free`
              : gt`Almost out of disk space`}
          </span>
          <span className="text-muted-foreground">
            {gt`Agents fail once the disk is full. Free space or remove unused worktrees.`}
          </span>
        </>
      ) : level === "warning" ? (
        <span className="text-warning-foreground">
          {warningFree !== null
            ? gt`Running low on disk space · ${{ free: warningFree }} free`
            : gt`Running low on disk space`}
        </span>
      ) : null}
      <div
        className={
          level !== null
            ? "mt-1.5 flex flex-col gap-0.5 border-t border-border/60 pt-1.5"
            : "flex flex-col gap-0.5"
        }
      >
        <span className="text-foreground">{summaryHeadline}</span>
        <span className="text-muted-foreground">{summaryDetail}</span>
      </div>
      {showDiskBreakdown ? (
        <div className="mt-1.5 grid grid-cols-[minmax(0,1fr)_auto_auto] items-baseline gap-x-3 gap-y-0.5 border-t border-border/60 pt-1.5 tabular-nums">
          {storage.disks.map((disk) => (
            <div key={disk.mount} className="col-span-3 grid grid-cols-subgrid items-baseline">
              <span className="flex min-w-0 items-baseline gap-1.5">
                <span
                  dir={disk.displayName === disk.mount ? "ltr" : "auto"}
                  className="truncate text-foreground"
                >
                  {disk.displayName}
                </span>
                {disk.isT3Storage ? (
                  <span className="shrink-0 text-3xs text-muted-foreground">T3</span>
                ) : null}
              </span>
              <span className="whitespace-nowrap text-end text-foreground/80">
                {`${formatBytes(disk.usedBytes)} / ${formatBytes(disk.totalBytes)}`}
              </span>
              <span className="whitespace-nowrap text-end text-muted-foreground">
                {`${disk.usedPercent}%`}
              </span>
            </div>
          ))}
        </div>
      ) : null}
    </>
  );
}

/**
 * The machine's latest live sample and its verdict while `active`, or null while it is disconnected.
 * A reconnecting query keeps its last sample, also briefly after it reconnects, so live gauges
 * stay hidden until a sample newer than the one held when the connection dropped arrives.
 */
function useLiveMachineLoad(environmentId: EnvironmentId, active: boolean) {
  const result = useAtomValue(
    active
      ? serverEnvironment.liveHostResources({ environmentId, input: {} })
      : IDLE_HOST_RESOURCES_ATOM,
  );
  const health = useAtomValue(
    active ? environmentMachineHealthAtom(environmentId) : IDLE_HEALTH_ATOM,
  );
  const pressure = useAtomValue(environmentHostPressureAtom, (pressures) =>
    pressures.get(environmentId),
  );
  const connected = useAtomValue(
    environmentPresentations.presentationsAtom,
    (presentations) => presentations.get(environmentId)?.connection.phase === "connected",
  );
  const sample = result._tag === "Success" ? result.value : null;
  const [staleSample, setStaleSample] = useState<typeof sample>(null);
  if (!connected && sample !== null && sample !== staleSample) setStaleSample(sample);
  if (!connected || sample === null || sample === staleSample || health === null) return null;
  return { sample, pressure, health };
}

/** CPU, memory and disk on the machine the thread runs on, colored by whether work there stalls. */
export function ThreadDetailsMachineLoad({
  environmentId,
}: {
  readonly environmentId: EnvironmentId;
}) {
  const gt = useGT();
  const hiddenThread = use(HiddenThreadContext);
  const documentVisible = useDocumentVisible();
  const load = useLiveMachineLoad(environmentId, !hiddenThread && documentVisible);
  if (load === null) return null;
  return (
    <ThreadDetailsSection
      headingId="thread-details-machine-load-heading"
      title={gt`Machine load`}
      showHeading={false}
      data-thread-details-compact-rows
    >
      <div className="grid grid-cols-[auto_minmax(1.5rem,1fr)_auto] gap-x-3 text-xs">
        <MachineLoadRows snapshot={load.sample} pressure={load.pressure} health={load.health} />
      </div>
    </ThreadDetailsSection>
  );
}

/** CPU, memory and disk rows for a three-column `grid-cols-[auto_minmax(..,1fr)_auto]` grid. */
function MachineLoadRows({
  snapshot,
  pressure,
  health,
}: {
  readonly snapshot: HostResourcesSnapshot;
  readonly pressure: HostPressure | undefined;
  readonly health: MachineHealth;
}) {
  const gt = useGT();
  const usedMemory = snapshot.totalMemoryBytes - snapshot.availableMemoryBytes;
  const storage = summarizeHostStorage(snapshot);
  const cpuTone = toneOf(machineProblemLevel(health, "cpu"));
  const memoryTone = toneOf(machineProblemLevel(health, "memory"));
  const ioTone = toneOf(machineProblemLevel(health, "io"));
  // The row shows T3 Code's volume where it is known, and all of them together otherwise.
  const t3Disk = storage?.primarySource === "t3" ? storage.disks.find((d) => d.isT3Storage) : null;
  const diskLevel = t3Disk
    ? machineDiskLevel(health, t3Disk.mount)
    : machineProblemLevel(health, "disk");
  const ioDetail = gt`Some tasks are waiting for disk reads or writes.`;
  return (
    <>
      <UsageRow
        label={gt({ context: "machine load row label" })`CPU`}
        fill={snapshot.cpuUtilization === null ? null : percentOf(snapshot.cpuUtilization)}
        tone={cpuTone}
        muted
        value={
          snapshot.cpuUtilization === null
            ? gt`Unavailable`
            : `${percentOf(snapshot.cpuUtilization)}%`
        }
        tooltip={
          <span className="text-foreground">
            {pressure?.cpu === undefined || pressure.cpu === "none"
              ? gt`${plural(
                  { count: snapshot.cpuCount },
                  {
                    one: part`${{ count: snapshot.cpuCount }} CPU`,
                    other: part`${{ count: snapshot.cpuCount }} CPUs`,
                  },
                )}`
              : gt`Some tasks are waiting for a free CPU.`}
          </span>
        }
      />
      <UsageRow
        label={gt({ context: "machine load row label" })`Memory`}
        fill={
          snapshot.totalMemoryBytes > 0 ? percentOf(usedMemory / snapshot.totalMemoryBytes) : null
        }
        tone={memoryTone}
        muted
        value={`${formatBytes(usedMemory)} / ${formatBytes(snapshot.totalMemoryBytes)}`}
        tooltip={
          <span className="text-foreground">
            {pressure?.memory === undefined || pressure.memory === "none"
              ? gt`${{ available: formatBytes(snapshot.availableMemoryBytes) }} available`
              : gt`Agents keep waiting while the system frees up memory.`}
          </span>
        }
      />
      {storage !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Disk`}
          fill={storage.primary.usedPercent}
          tone={toneOf(diskLevel)}
          muted
          value={`${formatBytes(storage.primary.usedBytes)} / ${formatBytes(storage.primary.totalBytes)}`}
          ariaValue={gt`${{ used: formatBytes(storage.primary.usedBytes) }} of ${{ total: formatBytes(storage.primary.totalBytes) }} used, ${{ free: formatBytes(storage.primary.freeBytes) }} free`}
          tooltip={
            <DiskTooltip
              storage={storage}
              level={diskLevel}
              pressureFreeBytes={pressure?.diskFreeBytes}
            />
          }
        />
      ) : null}
      {ioTone !== null ? (
        <UsageRow
          label={gt({ context: "machine load row label" })`Disk I/O`}
          fill={null}
          tone={ioTone}
          value={
            ioTone === "error"
              ? gt({ context: "disk I/O wait time" })`High wait time`
              : gt({ context: "disk I/O wait time" })`Elevated wait time`
          }
          description={[ioDetail]}
          tooltip={ioDetail}
        />
      ) : null}
    </>
  );
}
