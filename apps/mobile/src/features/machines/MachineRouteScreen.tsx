import type {
  MachineCache,
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts/machineAgent";
import type { HostPressureLevel } from "@t3tools/contracts/resourceTelemetry";
import {
  cpuFraction,
  machineDotState,
  machineSnapshot,
  machineStatusLabel,
  memoryFraction,
  memoryUsedBytes,
  percentOf,
  uptimeLabel,
} from "@t3tools/client-runtime/machine-presentation";
import { formatBytes } from "@t3tools/shared/formatBytes";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { T, Var, useGT, useMessages } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import Svg, { Polyline } from "react-native-svg";
import { withUniwind } from "uniwind";

import { RelativeTime } from "../../components/RelativeTime";
import { AppBar } from "../../components/ui/AppBar";
import { AppText as Text } from "../../components/ui/AppText";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { cn } from "../../lib/cn";
import { useMachines, type MachineListEntry } from "../../state/machines";
import { ConnectionStatusDot } from "../connection/ConnectionStatusDot";

export type MachineRouteParams = {
  readonly machineKey: string;
};

const MAX_CONTENT_WIDTH = 720;
const TOP_PROCESSES = 5;
const HISTORY_WINDOW_MS = 60 * 60 * 1000;
const ThemedSvg = withUniwind(Svg);

const PRESSURE_BAR_CLASS: Record<HostPressureLevel, string> = {
  none: "bg-primary",
  elevated: "bg-warning-foreground",
  severe: "bg-danger-foreground",
};

const shortPath = (path: string) => path.split("/").filter(Boolean).slice(-2).join("/");
const unitName = (unit: string) => unit.replace(/\.service$/, "");

/** One machine, read-only: what it runs and how loaded it is. */
export function MachineRouteScreen({ route }: StaticScreenProps<MachineRouteParams>) {
  const gt = useGT();
  const navigation = useNavigation();
  const { ready, entries } = useMachines(true);
  const entry = entries.find((candidate) => candidate.key === route.params.machineKey);
  return (
    <View className="flex-1 bg-screen">
      <AppBar
        title={entry?.label ?? gt({ context: "page title for one computer" })`Machine`}
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
        }}
      />
      {entry !== undefined ? (
        <MachineBody entry={entry} />
      ) : ready ? (
        <EmptyState
          variant="plain"
          title={gt`Machine not found`}
          detail={gt`It may have been removed, or its environment is not connected.`}
        />
      ) : null}
    </View>
  );
}

function MachineBody({ entry }: { readonly entry: MachineListEntry }) {
  const insets = useSafeAreaInsets();
  const snapshot = machineSnapshot(entry);
  const card = entry.card;
  return (
    <ScreenScrollView
      contentInsetAdjustmentBehavior="automatic"
      showsVerticalScrollIndicator={false}
      className="flex-1"
      contentContainerClassName="px-5 pt-4"
      contentContainerStyle={{ paddingBottom: Math.max(insets.bottom, 18) + 18 }}
    >
      <View className="w-full gap-6 self-center" style={{ maxWidth: MAX_CONTENT_WIDTH }}>
        <MachineFacts entry={entry} snapshot={snapshot} />
        {snapshot !== null && card !== null ? (
          <>
            <MachineLoad card={card} snapshot={snapshot} />
            <MachineHistory snapshot={snapshot} history={entry.history} />
            <ProcessSection
              kind="cpu"
              groups={snapshot.topByCpu}
              // Share of one core, as top and Activity Monitor show it.
              value={(group) => `${Math.round(group.cpuCores * 100)}%`}
            />
            <ProcessSection
              kind="memory"
              groups={snapshot.topByMemory}
              value={(group) => formatBytes(group.memoryBytes)}
            />
            {card.slow ? <MachineSlowSections slow={card.slow} /> : null}
          </>
        ) : null}
      </View>
    </ScreenScrollView>
  );
}

function FactRow(props: {
  readonly label: string;
  readonly value: ReactNode;
  readonly leading?: ReactNode;
  readonly tone?: "warning";
}) {
  return (
    <View className="min-h-12 flex-row items-center gap-3 px-4 py-3">
      <Text textRole="body" className="min-w-0 shrink text-foreground" numberOfLines={1}>
        {props.label}
      </Text>
      {/* Process and container names can be long; the value must stay readable beside them. */}
      <View
        className="flex-1 flex-row items-center justify-end gap-1.5"
        style={{ minWidth: "30%" }}
      >
        {props.leading}
        <Text
          textRole="body"
          className={cn(
            "shrink text-right",
            props.tone === "warning" ? "text-warning-foreground" : "text-foreground-muted",
          )}
          numberOfLines={2}
          ellipsizeMode="middle"
        >
          {props.value}
        </Text>
      </View>
    </View>
  );
}

function MachineFacts(props: {
  readonly entry: MachineListEntry;
  readonly snapshot: MachineSnapshot | null;
}) {
  const gt = useGT();
  const m = useMessages();
  const { entry, snapshot } = props;
  const card = entry.card;
  const updates = card?.slow?.pendingUpdates ?? null;
  const versions = [
    card?.t3Version ? gt`T3 Code ${{ version: card.t3Version }}` : null,
    card?.agentVersion ? gt`Agent ${{ version: card.agentVersion }}` : null,
    card?.kernel ? gt`Kernel ${{ version: card.kernel }}` : null,
  ].filter((version) => version !== null);
  return (
    <ListSection>
      <FactRow
        label={gt`Status`}
        leading={<ConnectionStatusDot state={machineDotState(entry)} pulse={false} size={8} />}
        value={machineStatusLabel(entry, m)}
      />
      {card?.osName ? <FactRow label={gt`System`} value={card.osName} /> : null}
      {snapshot !== null ? (
        <FactRow
          label={gt({ context: "how long a computer has been running" })`Uptime`}
          value={uptimeLabel(snapshot, m)}
        />
      ) : null}
      {entry.via !== null ? (
        <FactRow
          label={gt({ context: "the environment a machine is reached through" })`Via`}
          value={entry.via.label}
        />
      ) : null}
      {card?.latencyMs != null ? (
        <FactRow
          label={gt({ context: "network round trip time" })`Latency`}
          value={gt`${{ milliseconds: card.latencyMs }} ms`}
        />
      ) : null}
      {card?.tailscale ? (
        <FactRow
          label={gt`Tailscale`}
          value={
            card.tailscale.direct
              ? gt`Direct`
              : card.tailscale.relay === null
                ? gt`Relayed`
                : gt`Relayed via ${{ region: card.tailscale.relay }}`
          }
        />
      ) : null}
      {updates !== null && updates > 0 ? (
        <FactRow
          label={gt({ context: "software updates" })`Updates`}
          value={gt`${{ count: updates }} available`}
        />
      ) : null}
      {versions.length > 0 ? <FactRow label={gt`Versions`} value={versions.join(" · ")} /> : null}
    </ListSection>
  );
}

function Meter(props: {
  readonly label: string;
  readonly value: string;
  readonly fraction: number | null;
  readonly level: HostPressureLevel;
}) {
  return (
    <View className="gap-2 px-4 py-3">
      <View className="flex-row items-baseline justify-between gap-3">
        <Text textRole="body" className="shrink text-foreground" numberOfLines={1}>
          {props.label}
        </Text>
        <Text textRole="footnote" className="tabular-nums text-foreground-muted">
          {props.value}
        </Text>
      </View>
      {props.fraction === null ? null : (
        <View className="h-1.5 overflow-hidden rounded-full bg-subtle-strong">
          <View
            className={cn("h-full rounded-full", PRESSURE_BAR_CLASS[props.level])}
            style={{ width: `${percentOf(props.fraction)}%` }}
          />
        </View>
      )}
    </View>
  );
}

function MachineLoad(props: { readonly card: MachineCard; readonly snapshot: MachineSnapshot }) {
  const gt = useGT();
  const { snapshot } = props;
  const pressure = props.card.pressure;
  const { memory, battery } = snapshot;
  const cpu = cpuFraction(snapshot);
  const temperature = snapshot.cpuTemperatureCelsius;
  const throttled = snapshot.thermalThrottled === true;
  return (
    <ListSection title={gt({ context: "section title, how busy a computer is" })`Load`}>
      <Meter
        label={gt({ context: "machine load row label" })`CPU`}
        value={
          cpu === null
            ? gt`${{ count: snapshot.cpu.count }} cores`
            : gt`${{ percent: percentOf(cpu) }}% of ${{ count: snapshot.cpu.count }} cores`
        }
        fraction={cpu}
        level={pressure?.cpu ?? "none"}
      />
      <Meter
        label={gt({ context: "machine load row label" })`Memory`}
        value={`${formatBytes(memoryUsedBytes(snapshot))} / ${formatBytes(memory.totalBytes)}`}
        fraction={memoryFraction(snapshot)}
        level={pressure?.memory ?? "none"}
      />
      {memory.swapTotalBytes > 0 ? (
        <Meter
          label={gt({ context: "machine load row label" })`Swap`}
          value={`${formatBytes(memory.swapUsedBytes)} / ${formatBytes(memory.swapTotalBytes)}`}
          fraction={memory.swapUsedBytes / memory.swapTotalBytes}
          level="none"
        />
      ) : null}
      {snapshot.disks.map((disk) => (
        <Meter
          key={disk.mount}
          label={disk.label ?? disk.mount}
          value={gt`${{ size: formatBytes(disk.freeBytes) }} free of ${{ total: formatBytes(disk.totalBytes) }}`}
          fraction={disk.totalBytes > 0 ? 1 - disk.freeBytes / disk.totalBytes : null}
          level={disk.isT3Storage ? (pressure?.disk ?? "none") : "none"}
        />
      ))}
      {temperature !== null ? (
        <Meter
          label={gt({ context: "machine load row label" })`Temperature`}
          value={
            throttled ? gt`${{ degrees: temperature }} °C, slowing the CPU` : `${temperature} °C`
          }
          // A CPU near 100 °C is throttling; the bar reads against that ceiling.
          fraction={temperature / 100}
          level={
            temperature >= 90 ? "severe" : temperature >= 80 || throttled ? "elevated" : "none"
          }
        />
      ) : null}
      {battery !== null ? (
        <Meter
          label={gt({ context: "machine load row label" })`Battery`}
          value={
            battery.charging
              ? gt`${{ percent: battery.percent }}%, charging`
              : `${battery.percent}%`
          }
          fraction={battery.percent / 100}
          level={
            battery.onPower || battery.percent > 20
              ? "none"
              : battery.percent <= 10
                ? "severe"
                : "elevated"
          }
        />
      ) : null}
    </ListSection>
  );
}

function MachineHistory(props: {
  readonly snapshot: MachineSnapshot;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
}) {
  const gt = useGT();
  // Compared with the agent's own clock, never this device's.
  const since = props.snapshot.sampledAt - HISTORY_WINDOW_MS;
  const points = props.history.filter((point) => point.sampledAt >= since);
  if (points.length < 2) return null;
  const totalBytes = props.snapshot.memory.totalBytes;
  return (
    <ListSection title={gt({ context: "section title, charts of recent load" })`Last hour`}>
      <Sparkline
        label={gt({ context: "machine load row label" })`CPU`}
        since={since}
        until={props.snapshot.sampledAt}
        points={points.map((point) => ({ at: point.sampledAt, value: point.cpuUtilization }))}
      />
      {totalBytes > 0 ? (
        <Sparkline
          label={gt({ context: "machine load row label" })`Memory`}
          since={since}
          until={props.snapshot.sampledAt}
          points={points.map((point) => ({
            at: point.sampledAt,
            value: point.memoryUsedBytes / totalBytes,
          }))}
        />
      ) : null}
    </ListSection>
  );
}

const SPARKLINE_HEIGHT = 40;

function Sparkline(props: {
  readonly label: string;
  readonly since: number;
  readonly until: number;
  readonly points: ReadonlyArray<{ readonly at: number; readonly value: number | null }>;
}) {
  const [width, setWidth] = useState(0);
  const span = Math.max(1, props.until - props.since);
  const drawn = props.points.filter((point) => point.value !== null);
  const peak = Math.max(0, ...drawn.map((point) => point.value ?? 0));
  const line = drawn
    .map((point) => {
      const x = ((point.at - props.since) / span) * width;
      const y = (1 - Math.max(0, Math.min(1, point.value ?? 0))) * (SPARKLINE_HEIGHT - 2) + 1;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <View className="gap-2 px-4 py-3">
      <View className="flex-row items-baseline justify-between gap-3">
        <Text textRole="body" className="text-foreground">
          {props.label}
        </Text>
        <Text textRole="footnote" className="tabular-nums text-foreground-muted">
          <T>
            Peak <Var>{percentOf(peak)}</Var>%
          </T>
        </Text>
      </View>
      <View
        accessibilityElementsHidden
        importantForAccessibility="no-hide-descendants"
        style={{ height: SPARKLINE_HEIGHT }}
        onLayout={(event) => setWidth(event.nativeEvent.layout.width)}
      >
        {width > 0 && drawn.length >= 2 ? (
          <ThemedSvg width={width} height={SPARKLINE_HEIGHT} colorClassName="accent-primary">
            <Polyline
              points={line}
              fill="none"
              stroke="currentColor"
              strokeWidth={1.5}
              strokeLinejoin="round"
              strokeLinecap="round"
            />
          </ThemedSvg>
        ) : null}
      </View>
    </View>
  );
}

function ProcessSection(props: {
  readonly kind: "cpu" | "memory";
  readonly groups: ReadonlyArray<MachineProcessGroup>;
  readonly value: (group: MachineProcessGroup) => string;
}) {
  const gt = useGT();
  if (props.groups.length === 0) return null;
  return (
    <ListSection title={props.kind === "cpu" ? gt`Top CPU` : gt`Top memory`}>
      {props.groups.slice(0, TOP_PROCESSES).map((group) => (
        <FactRow
          key={group.name}
          label={group.count > 1 ? `${group.name} ×${group.count}` : group.name}
          value={props.value(group)}
        />
      ))}
    </ListSection>
  );
}

function MachineSlowSections({ slow }: { readonly slow: NonNullable<MachineCard["slow"]> }) {
  const gt = useGT();
  const failed = slow.services?.failedUnits ?? [];
  const watched = (slow.services?.watched ?? []).filter(
    (service) => !failed.includes(service.unit),
  );
  const containers = slow.containers ?? [];
  const devServers = slow.devServers ?? [];
  const worktrees = slow.worktrees ?? [];
  const caches = slow.caches ?? [];
  const cacheLabel = (cache: MachineCache) =>
    cache.kind === "cargo-target"
      ? gt`Cargo build in ${{ name: shortPath(cache.path.replace(/\/target$/, "")) }}`
      : {
          bun: "Bun",
          pnpm: "pnpm",
          npm: "npm",
          "cargo-registry": gt`Cargo registry`,
          playwright: "Playwright",
        }[cache.kind];
  return (
    <>
      {failed.length > 0 || watched.length > 0 ? (
        <ListSection title={gt`Services`}>
          {failed.map((unit) => (
            <FactRow
              key={`failed:${unit}`}
              label={unitName(unit)}
              value={gt`Failed`}
              tone="warning"
            />
          ))}
          {watched.map((service) => (
            <FactRow
              key={`${service.scope}:${service.unit}`}
              label={unitName(service.unit)}
              value={service.state}
              tone={service.state === "active" ? undefined : "warning"}
            />
          ))}
        </ListSection>
      ) : null}
      {containers.length > 0 ? (
        <ListSection title={gt`Containers`}>
          {containers.map((container) => (
            <FactRow key={container.name} label={container.name} value={container.state} />
          ))}
        </ListSection>
      ) : null}
      {devServers.length > 0 ? (
        <ListSection title={gt`Dev servers`}>
          {devServers.map((server) => (
            <FactRow key={server.url} label={server.name} value={server.url} />
          ))}
        </ListSection>
      ) : null}
      {worktrees.length > 0 ? (
        <ListSection title={gt`Worktrees`}>
          {worktrees.map((worktree) => (
            <View key={worktree.path} className="min-h-14 flex-row items-center gap-3 px-4 py-3">
              <View className="min-w-0 flex-1 gap-0.5">
                <Text
                  textRole="body"
                  className="text-foreground"
                  numberOfLines={1}
                  ellipsizeMode="head"
                >
                  {shortPath(worktree.path)}
                </Text>
                <Text textRole="footnote" className="text-foreground-muted" numberOfLines={1}>
                  <T>
                    Changed{" "}
                    <Var>
                      <RelativeTime timestamp={new Date(worktree.modifiedAt).toISOString()} />
                    </Var>
                  </T>
                </Text>
              </View>
              <Text textRole="footnote" className="tabular-nums text-foreground-muted">
                {worktree.uniqueBytes === worktree.totalBytes
                  ? formatBytes(worktree.totalBytes)
                  : gt`${{ unique: formatBytes(worktree.uniqueBytes) }} of ${{ total: formatBytes(worktree.totalBytes) }}`}
              </Text>
            </View>
          ))}
        </ListSection>
      ) : null}
      {caches.length > 0 ? (
        <ListSection title={gt`Caches`}>
          {caches.map((cache) => (
            <FactRow key={cache.path} label={cacheLabel(cache)} value={formatBytes(cache.bytes)} />
          ))}
        </ListSection>
      ) : null}
    </>
  );
}
