import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type {
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts/machineAgent";
import {
  cpuFraction,
  machineBytes,
  machineCacheLabel,
  machineDiskLevel,
  type MachineFix,
  type MachineHealth,
  machineHealthLabel,
  machineProblemDetail,
  machineProblemFixes,
  machineProblemLevel,
  type MachineProblemLevel,
  machineProblemTitle,
  machineSilenceDetail,
  machineSilenceLabel,
  machineSnapshot,
  machineStateLabel,
  memoryFraction,
  memoryUsedBytes,
  percentOf,
  shortMachinePath,
  unitName,
} from "@t3tools/client-runtime/machine-presentation";
import { type MachineListEntry, runMachineActions } from "@t3tools/client-runtime/state/machines";
import { formatPercent } from "@t3tools/shared/usageFormat";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { T, Var, useGT, useMessages } from "gt-react-native";
import { memo, useState } from "react";
import { View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import Svg, { Polyline } from "react-native-svg";
import { withUniwind } from "uniwind";
import { RelativeTime } from "../../components/RelativeTime";
import { AppBar } from "../../components/ui/AppBar";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { cn } from "../../lib/cn";
import { machinesEnvironment, useMachines } from "../../state/machines";
import { useEnvironmentScope } from "../../state/session";
import { useAtomCommand } from "../../state/use-atom-command";
import { LEVEL_BAR_CLASS, LevelIcon, levelTextClass } from "./machineLevel";

export type MachineRouteParams = {
  readonly machineKey: string;
};

const MAX_CONTENT_WIDTH = 720;
const TOP_PROCESSES = 5;
const HISTORY_WINDOW_MS = 60 * 60 * 1000;
const ThemedSvg = withUniwind(Svg);

/** What is wrong with one machine, how loaded it is and what it runs. */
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

const MachineBody = memo(function MachineBody({ entry }: { readonly entry: MachineListEntry }) {
  const locale = useFormattingLocale();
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
        <MachineVerdict entry={entry} />
        {snapshot !== null && card !== null ? (
          <>
            <MachineLoad snapshot={snapshot} health={entry.health} />
            <MachineHistory snapshot={snapshot} health={entry.health} history={entry.history} />
            <ProcessSection
              kind="cpu"
              groups={snapshot.topByCpu}
              // Share of one core, as top and Activity Monitor show it.
              value={(group) => formatPercent(Math.round(group.cpuCores * 100) / 100, 0, locale)}
            />
            <ProcessSection
              kind="memory"
              groups={snapshot.topByMemory}
              value={(group) => machineBytes(group.memoryBytes, locale)}
            />
            {card.slow ? <MachineSlowSections slow={card.slow} /> : null}
          </>
        ) : null}
        <MachineFacts entry={entry} snapshot={snapshot} />
      </View>
    </ScreenScrollView>
  );
});

/** What is wrong and what can be done about it, or that nothing is. */
function MachineVerdict({ entry }: { readonly entry: MachineListEntry }) {
  const m = useMessages();
  const locale = useFormattingLocale();
  const { health, card, environmentId } = entry;
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  const runAction = useAtomCommand(machinesEnvironment.action);
  if (health.problems.length === 0) {
    return (
      <ListSection>
        <VerdictRow
          level={health.level}
          title={
            health.silence === null
              ? machineHealthLabel(health.level, m)
              : machineSilenceLabel(health.silence, m)
          }
          detail={health.silence === null ? null : machineSilenceDetail(health.silence, m)}
        />
      </ListSection>
    );
  }
  return (
    <ListSection separated>
      {health.problems.map((problem) => {
        // A machine relayed through another server takes actions only there.
        const fixes =
          canOperate && entry.via === null && card !== null
            ? machineProblemFixes(problem, entry, m, locale)
            : [];
        return (
          <View
            key={problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind}
            className={fixes.length > 0 ? "pb-2" : undefined}
          >
            <VerdictRow
              level={problem.level}
              title={machineProblemTitle(problem, m, locale)}
              detail={machineProblemDetail(problem, m, locale)}
            />
            {fixes.map((fix) => (
              <FixRow
                key={fix.key}
                fix={fix}
                run={(action) => runAction({ environmentId, input: { id: card!.id, action } })}
              />
            ))}
          </View>
        );
      })}
    </ListSection>
  );
}

function VerdictRow(props: {
  readonly level: MachineHealth["level"];
  readonly title: string;
  readonly detail: string | null;
}) {
  return (
    <View className="flex-row gap-3 px-4 py-3.5" accessible>
      <View className="pt-0.5">
        <LevelIcon level={props.level} size={20} />
      </View>
      <View className="min-w-0 flex-1 gap-0.5">
        <Text
          textRole="body"
          className={cn("font-t3-medium", levelTextClass(props.level, "text-foreground"))}
        >
          {props.title}
        </Text>
        {props.detail === null ? null : (
          <Text textRole="footnote" className="text-foreground-muted">
            {props.detail}
          </Text>
        )}
      </View>
    </View>
  );
}

function FixRow(props: {
  readonly fix: MachineFix;
  readonly run: Parameters<typeof runMachineActions>[1];
}) {
  const gt = useGT();
  const [running, setRunning] = useState(false);
  const { fix } = props;
  const start = async () => {
    setRunning(true);
    const { succeeded, error } = await runMachineActions(fix.actions, props.run);
    setRunning(false);
    if (!succeeded) {
      Dialog.alert(fix.title, error instanceof Error ? error.message : gt`That did not work.`);
    }
  };
  return (
    <View className="flex-row flex-wrap items-center gap-x-3 gap-y-1.5 py-1 pl-12 pr-4">
      {/* A button that leaves less than this goes under the name. */}
      <View className="min-w-36 flex-1 gap-0.5">
        <Text textRole="footnote" numberOfLines={2}>
          {fix.subject}
        </Text>
        {fix.amount === null ? null : (
          <Text textRole="footnote" className="tabular-nums text-foreground-muted">
            {fix.amount}
          </Text>
        )}
      </View>
      <Button
        label={fix.label}
        accessibilityLabel={`${fix.label}, ${fix.subject}`}
        size="compact"
        loading={running}
        onPress={() =>
          void Dialog.confirm({
            title: fix.title,
            message: fix.description ?? undefined,
            confirmText: fix.label,
            destructive: true,
            onConfirm: () => void start(),
          })
        }
      />
    </View>
  );
}

function FactRow(props: {
  readonly label: string;
  readonly value: string;
  readonly level?: MachineProblemLevel | null;
}) {
  return (
    <View className="min-h-12 flex-row flex-wrap items-center justify-between gap-x-3 gap-y-1 px-4 py-3">
      <Text textRole="body" className="shrink text-foreground" numberOfLines={2}>
        {props.label}
      </Text>
      {/* Where both do not fit, the value goes on its own line. */}
      <View className="shrink flex-row items-center gap-1.5">
        {props.level == null ? null : <LevelIcon level={props.level} size={14} />}
        <Text
          textRole="body"
          className={cn("shrink", levelTextClass(props.level ?? null, "text-foreground-muted"))}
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
      {card?.osName ? <FactRow label={gt`System`} value={card.osName} /> : null}
      {snapshot !== null && snapshot.uptimeSeconds > 0 ? (
        <FactRow
          label={gt({ context: "how long a computer has been running" })`Uptime`}
          value={formatDuration(snapshot.uptimeSeconds * 1000, m)}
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
  readonly level: MachineProblemLevel | null;
}) {
  return (
    <View className="gap-2 px-4 py-3">
      <View className="flex-row flex-wrap items-center justify-between gap-x-3">
        <Text textRole="body" className="shrink text-foreground" numberOfLines={1}>
          {props.label}
        </Text>
        <View className="shrink flex-row items-center gap-1.5">
          {props.level === null ? null : <LevelIcon level={props.level} size={14} />}
          <Text
            textRole="footnote"
            className={cn(
              "shrink tabular-nums",
              levelTextClass(props.level, "text-foreground-muted"),
            )}
          >
            {props.value}
          </Text>
        </View>
      </View>
      {props.fraction === null ? null : (
        <View className="h-1.5 overflow-hidden rounded-full bg-subtle-strong">
          <View
            className={cn(
              "h-full rounded-full",
              props.level === null ? "bg-primary" : LEVEL_BAR_CLASS[props.level],
            )}
            style={{ width: `${percentOf(props.fraction)}%` }}
          />
        </View>
      )}
    </View>
  );
}

function MachineLoad(props: {
  readonly snapshot: MachineSnapshot;
  readonly health: MachineHealth;
}) {
  const gt = useGT();
  const locale = useFormattingLocale();
  const bytes = (value: number) => machineBytes(value, locale);
  const { snapshot, health } = props;
  const { memory, battery } = snapshot;
  const cpu = cpuFraction(snapshot);
  const temperature = snapshot.cpuTemperatureCelsius;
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
        level={machineProblemLevel(health, "cpu")}
      />
      <Meter
        label={gt({ context: "machine load row label" })`Memory`}
        value={`${bytes(memoryUsedBytes(snapshot))} / ${bytes(memory.totalBytes)}`}
        fraction={memoryFraction(snapshot)}
        level={machineProblemLevel(health, "memory")}
      />
      {memory.swapTotalBytes > 0 ? (
        <Meter
          label={gt({ context: "machine load row label" })`Swap`}
          value={`${bytes(memory.swapUsedBytes)} / ${bytes(memory.swapTotalBytes)}`}
          fraction={memory.swapUsedBytes / memory.swapTotalBytes}
          level={machineProblemLevel(health, "swap")}
        />
      ) : null}
      {snapshot.disks.map((disk) => (
        <Meter
          key={disk.mount}
          label={disk.label ?? disk.mount}
          value={gt`${{ size: bytes(disk.freeBytes) }} free of ${{ total: bytes(disk.totalBytes) }}`}
          fraction={disk.totalBytes > 0 ? 1 - disk.freeBytes / disk.totalBytes : null}
          level={machineDiskLevel(health, disk.mount)}
        />
      ))}
      {temperature !== null ? (
        <Meter
          label={gt({ context: "machine load row label" })`Temperature`}
          value={`${temperature.toLocaleString(locale)} °C`}
          // A CPU near 100 °C is throttling; the bar reads against that ceiling.
          fraction={temperature / 100}
          level={machineProblemLevel(health, "heat")}
        />
      ) : null}
      {battery !== null ? (
        <Meter
          label={gt({ context: "machine load row label" })`Battery`}
          value={
            battery.charging
              ? gt`${{ percent: battery.percent }}%, charging`
              : formatPercent(battery.percent / 100, 0, locale)
          }
          fraction={battery.percent / 100}
          level={machineProblemLevel(health, "battery")}
        />
      ) : null}
    </ListSection>
  );
}

function MachineHistory(props: {
  readonly snapshot: MachineSnapshot;
  readonly health: MachineHealth;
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
        level={machineProblemLevel(props.health, "cpu")}
        since={since}
        until={props.snapshot.sampledAt}
        points={points.map((point) => ({ at: point.sampledAt, value: point.cpuUtilization }))}
      />
      {totalBytes > 0 ? (
        <Sparkline
          label={gt({ context: "machine load row label" })`Memory`}
          level={machineProblemLevel(props.health, "memory")}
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

const SPARKLINE_COLOR_CLASS: Record<MachineProblemLevel, string> = {
  critical: "accent-danger-foreground",
  warning: "accent-warning-foreground",
};

function Sparkline(props: {
  readonly label: string;
  readonly level: MachineProblemLevel | null;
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
          <ThemedSvg
            width={width}
            height={SPARKLINE_HEIGHT}
            colorClassName={
              props.level === null ? "accent-primary" : SPARKLINE_COLOR_CLASS[props.level]
            }
          >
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
  const m = useMessages();
  const locale = useFormattingLocale();
  const failed = slow.services?.failedUnits ?? [];
  const watched = (slow.services?.watched ?? []).filter(
    (service) => !failed.includes(service.unit),
  );
  const containers = slow.containers ?? [];
  const devServers = slow.devServers ?? [];
  const worktrees = slow.worktrees ?? [];
  const caches = slow.caches ?? [];
  return (
    <>
      {failed.length > 0 || watched.length > 0 ? (
        <ListSection title={gt`Services`}>
          {failed.map((unit) => (
            <FactRow
              key={`failed:${unit}`}
              label={unitName(unit)}
              value={machineStateLabel("failed", m)}
              level="warning"
            />
          ))}
          {watched.map((service) => (
            <FactRow
              key={`${service.scope}:${service.unit}`}
              label={unitName(service.unit)}
              value={machineStateLabel(service.state, m)}
              level={service.state === "failed" || service.state === "inactive" ? "warning" : null}
            />
          ))}
        </ListSection>
      ) : null}
      {containers.length > 0 ? (
        <ListSection title={gt`Containers`}>
          {containers.map((container) => (
            <FactRow
              key={container.name}
              label={container.name}
              value={machineStateLabel(container.state, m)}
              level={container.state === "restarting" ? "warning" : null}
            />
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
                  {shortMachinePath(worktree.path)}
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
                {machineBytes(worktree.uniqueBytes, locale)}
              </Text>
            </View>
          ))}
        </ListSection>
      ) : null}
      {caches.length > 0 ? (
        <ListSection title={gt`Caches`}>
          {caches.map((cache) => (
            <FactRow
              key={cache.path}
              label={machineCacheLabel(cache, m)}
              value={machineBytes(cache.bytes, locale)}
            />
          ))}
        </ListSection>
      ) : null}
    </>
  );
}
