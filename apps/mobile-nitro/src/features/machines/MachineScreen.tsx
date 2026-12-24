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
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import { type MachineListEntry, runMachineActions } from "@t3tools/client-runtime/state/machines";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type {
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts/machineAgent";
import { formatPercent } from "@t3tools/shared/usageFormat";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { msg } from "gt-i18n";
import { memo, type ReactNode, useState } from "react";
import { useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";
import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import type { MachinesRoutes } from "../../routes.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { useEnvironmentScope } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { alert, confirm } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { LevelIcon, levelColor } from "./machineLevel.tsx";
import { machinesEnvironment, useMachines } from "./machines.ts";

const MAX_CONTENT_WIDTH = 720;
const TOP_PROCESSES = 5;
const HISTORY_WINDOW_MS = 60 * 60 * 1000;
const HISTORY_SLOTS = 60;
const HISTORY_HEIGHT = 40;

/** apps/mobile's MachineRouteScreen: what is wrong with one machine, how loaded it is and what it runs. */
export function MachineScreen() {
  const theme = useTheme();
  const m = useMessages();
  const { machineKey } = useRoute().params as MachinesRoutes["Machine"];
  const { ready, entries } = useMachines(true);
  const entry = entries.find((candidate) => candidate.key === machineKey);
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{
          text: entry?.label ?? m(msg({ context: "page title for one computer" })`Machine`),
        }}
      />
      {entry !== undefined ? (
        <MachineBody entry={entry} />
      ) : ready ? (
        <ListMessage
          icon="desktopcomputer"
          title={m(msg`Machine not found`)}
          detail={m(msg`It may have been removed, or its environment is not connected.`)}
        />
      ) : null}
    </View>
  );
}

const MachineBody = memo(function MachineBody({ entry }: { readonly entry: MachineListEntry }) {
  const m = useMessages();
  const locale = useFormattingLocale();
  const bottomInset = useBottomInset();
  const snapshot = machineSnapshot(entry);
  const card = entry.card;
  // Compared with the agent's own clock, never this device's.
  const since = snapshot === null ? 0 : snapshot.sampledAt - HISTORY_WINDOW_MS;
  const recent = entry.history.filter((point) => point.sampledAt >= since);
  return (
    <ScrollPage
      gap={24}
      paddingHorizontal={20}
      paddingTop={16}
      paddingBottom={Math.max(bottomInset, 18) + 18}
    >
      <Section key="health">
        <MachineVerdict entry={entry} />
      </Section>
      {snapshot !== null && card !== null ? (
        <>
          <Section key="load">
            <MachineLoad snapshot={snapshot} health={entry.health} />
          </Section>
          {recent.length >= 2 ? (
            <Section key="history">
              <MachineHistory
                snapshot={snapshot}
                health={entry.health}
                since={since}
                points={recent}
              />
            </Section>
          ) : null}
          {snapshot.topByCpu.length > 0 ? (
            <Section key="cpu">
              <ProcessSection
                title={m(msg`Top CPU`)}
                groups={snapshot.topByCpu}
                // Share of one core, as top and Activity Monitor show it.
                value={(group) => formatPercent(Math.round(group.cpuCores * 100) / 100, 0, locale)}
              />
            </Section>
          ) : null}
          {snapshot.topByMemory.length > 0 ? (
            <Section key="memory">
              <ProcessSection
                title={m(msg`Top memory`)}
                groups={snapshot.topByMemory}
                value={(group) => machineBytes(group.memoryBytes, locale)}
              />
            </Section>
          ) : null}
          {card.slow ? <MachineSlowSections slow={card.slow} /> : null}
        </>
      ) : null}
      <Section key="facts">
        <MachineFacts entry={entry} snapshot={snapshot} />
      </Section>
    </ScrollPage>
  );
});

/** What is wrong and what can be done about it, or that nothing is. */
function MachineVerdict({ entry }: { readonly entry: MachineListEntry }) {
  const m = useMessages();
  const locale = useFormattingLocale();
  const { health, card, environmentId } = entry;
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  // A machine relayed through another server takes actions only there.
  const canFix = canOperate && entry.via === null && card !== null;
  if (health.problems.length === 0) {
    return (
      <GroupedSection>
        <VerdictRow
          level={health.level}
          title={
            health.silence === null
              ? machineHealthLabel(health.level, m)
              : machineSilenceLabel(health.silence, m)
          }
          detail={health.silence === null ? null : machineSilenceDetail(health.silence, m)}
        />
      </GroupedSection>
    );
  }
  return (
    <GroupedSection separated>
      {health.problems.map((problem) => {
        const fixes = canFix ? machineProblemFixes(problem, entry, m, locale) : [];
        return (
          <View
            key={problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind}
            layout={{ paddingBottom: fixes.length > 0 ? 8 : 0 }}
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
                run={(action) =>
                  runAtomCommand(appAtomRegistry, machinesEnvironment.action, {
                    environmentId,
                    input: { id: card!.id, action },
                  })
                }
              />
            ))}
          </View>
        );
      })}
    </GroupedSection>
  );
}

function VerdictRow(props: {
  readonly level: MachineHealth["level"];
  readonly title: string;
  readonly detail: string | null;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <View
      layout={{
        flexDirection: "row",
        gap: 12,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 14,
        paddingBottom: 14,
      }}
    >
      <LevelIcon level={props.level} size={20} />
      <View layout={{ flex: 1, gap: 2 }}>
        <Text
          fontSize={size("body")}
          fontWeight="medium"
          color={levelColor(theme, props.level) ?? theme.foreground}
          numberOfLines={0}
        >
          {props.title}
        </Text>
        {props.detail === null ? null : (
          <Text fontSize={size("footnote")} color={theme.muted} numberOfLines={0}>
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
  const theme = useTheme();
  const m = useMessages();
  const size = useTextRoles();
  const [running, setRunning] = useState(false);
  const { fix } = props;
  const start = async () => {
    const confirmed = await confirm({
      title: fix.title,
      message: fix.description ?? "",
      confirmText: fix.label,
      destructive: true,
    });
    if (!confirmed) return;
    setRunning(true);
    const { succeeded, error } = await runMachineActions(fix.actions, props.run);
    setRunning(false);
    if (!succeeded) {
      alert(fix.title, error instanceof Error ? error.message : m(msg("That did not work.")));
    }
  };
  return (
    <View
      layout={{
        flexDirection: "row",
        flexWrap: "wrap",
        alignItems: "center",
        rowGap: 6,
        columnGap: 12,
        paddingLeft: 48,
        paddingRight: 16,
        paddingTop: 4,
        paddingBottom: 4,
      }}
    >
      {/* A button that leaves less than this goes under the name. */}
      <View layout={{ flex: 1, minWidth: 140, gap: 2 }}>
        <Text fontSize={size("footnote")} color={theme.foreground} numberOfLines={2}>
          {fix.subject}
        </Text>
        {fix.amount === null ? null : (
          <Text fontSize={size("footnote")} color={theme.muted}>
            {fix.amount}
          </Text>
        )}
      </View>
      <Button label={fix.label} compact loading={running} onPress={() => void start()} />
    </View>
  );
}

/** Centers a block at the RN app's reading width on wide screens. */
function Section(props: { readonly children: ReactNode }) {
  return (
    <View layout={{ alignItems: "center" }}>
      <View layout={{ width: "100%", maxWidth: MAX_CONTENT_WIDTH }}>{props.children}</View>
    </View>
  );
}

function FactRow(props: {
  readonly label: string;
  readonly value: string;
  readonly level?: MachineProblemLevel | null;
}) {
  const theme = useTheme();
  return (
    <View
      layout={{
        flexDirection: "row",
        flexWrap: "wrap",
        alignItems: "center",
        justifyContent: "space-between",
        rowGap: 4,
        columnGap: 12,
        minHeight: 48,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 12,
        paddingBottom: 12,
      }}
    >
      <Text fontSize={17} color={theme.foreground} numberOfLines={2} layout={{ flexShrink: 1 }}>
        {props.label}
      </Text>
      {/* Where both do not fit, the value goes on its own line. */}
      <View layout={{ flexShrink: 1, flexDirection: "row", alignItems: "center", gap: 6 }}>
        {props.level == null ? null : <LevelIcon level={props.level} size={14} />}
        <Text
          fontSize={17}
          color={levelColor(theme, props.level ?? null) ?? theme.muted}
          numberOfLines={2}
          layout={{ flexShrink: 1 }}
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
  const m = useMessages();
  const { entry, snapshot } = props;
  const card = entry.card;
  const updates = card?.slow?.pendingUpdates ?? null;
  const versions = [
    card?.t3Version ? m(msg`T3 Code ${{ version: card.t3Version }}`) : null,
    card?.agentVersion ? m(msg`Agent ${{ version: card.agentVersion }}`) : null,
    card?.kernel ? m(msg`Kernel ${{ version: card.kernel }}`) : null,
  ].filter((version) => version !== null);
  return (
    <GroupedSection>
      {card?.osName ? <FactRow label={m(msg`System`)} value={card.osName} /> : null}
      {snapshot !== null && snapshot.uptimeSeconds > 0 ? (
        <FactRow
          label={m(msg({ context: "how long a computer has been running" })`Uptime`)}
          value={formatDuration(snapshot.uptimeSeconds * 1000, m)}
        />
      ) : null}
      {entry.via !== null ? (
        <FactRow
          label={m(msg({ context: "the environment a machine is reached through" })`Via`)}
          value={entry.via.label}
        />
      ) : null}
      {card?.latencyMs != null ? (
        <FactRow
          label={m(msg({ context: "network round trip time" })`Latency`)}
          value={m(msg`${{ milliseconds: card.latencyMs }} ms`)}
        />
      ) : null}
      {card?.tailscale ? (
        <FactRow
          label={m(msg`Tailscale`)}
          value={
            card.tailscale.direct
              ? m(msg`Direct`)
              : card.tailscale.relay === null
                ? m(msg`Relayed`)
                : m(msg`Relayed via ${{ region: card.tailscale.relay }}`)
          }
        />
      ) : null}
      {updates !== null && updates > 0 ? (
        <FactRow
          label={m(msg({ context: "software updates" })`Updates`)}
          value={m(msg`${{ count: updates }} available`)}
        />
      ) : null}
      {versions.length > 0 ? (
        <FactRow label={m(msg`Versions`)} value={versions.join(" · ")} />
      ) : null}
    </GroupedSection>
  );
}

function Meter(props: {
  readonly label: string;
  readonly value: string;
  readonly fraction: number | null;
  readonly level: MachineProblemLevel | null;
}) {
  const theme = useTheme();
  const color = levelColor(theme, props.level);
  return (
    <View layout={{ gap: 8, paddingLeft: 16, paddingRight: 16, paddingTop: 12, paddingBottom: 12 }}>
      <View
        layout={{
          flexDirection: "row",
          flexWrap: "wrap",
          alignItems: "center",
          justifyContent: "space-between",
          columnGap: 12,
        }}
      >
        <Text fontSize={17} color={theme.foreground} numberOfLines={1} layout={{ flexShrink: 1 }}>
          {props.label}
        </Text>
        <View layout={{ flexDirection: "row", alignItems: "center", gap: 6, flexShrink: 1 }}>
          {props.level === null ? null : <LevelIcon level={props.level} size={14} />}
          <Text fontSize={13} color={color ?? theme.muted} layout={{ flexShrink: 1 }}>
            {props.value}
          </Text>
        </View>
      </View>
      {props.fraction === null ? null : (
        <View
          layout={{ height: 6, overflow: "hidden" }}
          style={{ background: theme.subtleStrong, cornerRadius: 3 }}
        >
          <View
            layout={{ height: 6, width: `${percentOf(props.fraction)}%` }}
            style={{ background: color ?? theme.primary, cornerRadius: 3 }}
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
  const m = useMessages();
  const locale = useFormattingLocale();
  const bytes = (value: number) => machineBytes(value, locale);
  const { snapshot, health } = props;
  const { memory, battery } = snapshot;
  const cpu = cpuFraction(snapshot);
  const temperature = snapshot.cpuTemperatureCelsius;
  return (
    <GroupedSection title={m(msg({ context: "section title, how busy a computer is" })`Load`)}>
      <Meter
        label={m(msg({ context: "machine load row label" })`CPU`)}
        value={
          cpu === null
            ? m(msg`${{ count: snapshot.cpu.count }} cores`)
            : m(msg`${{ percent: percentOf(cpu) }}% of ${{ count: snapshot.cpu.count }} cores`)
        }
        fraction={cpu}
        level={machineProblemLevel(health, "cpu")}
      />
      <Meter
        label={m(msg({ context: "machine load row label" })`Memory`)}
        value={`${bytes(memoryUsedBytes(snapshot))} / ${bytes(memory.totalBytes)}`}
        fraction={memoryFraction(snapshot)}
        level={machineProblemLevel(health, "memory")}
      />
      {memory.swapTotalBytes > 0 ? (
        <Meter
          label={m(msg({ context: "machine load row label" })`Swap`)}
          value={`${bytes(memory.swapUsedBytes)} / ${bytes(memory.swapTotalBytes)}`}
          fraction={memory.swapUsedBytes / memory.swapTotalBytes}
          level={machineProblemLevel(health, "swap")}
        />
      ) : null}
      {snapshot.disks.map((disk) => (
        <Meter
          key={disk.mount}
          label={disk.label ?? disk.mount}
          value={m(
            msg`${{ size: bytes(disk.freeBytes) }} free of ${{ total: bytes(disk.totalBytes) }}`,
          )}
          fraction={disk.totalBytes > 0 ? 1 - disk.freeBytes / disk.totalBytes : null}
          level={machineDiskLevel(health, disk.mount)}
        />
      ))}
      {temperature !== null ? (
        <Meter
          label={m(msg({ context: "machine load row label" })`Temperature`)}
          value={`${temperature.toLocaleString(locale)} °C`}
          // A CPU near 100 °C is throttling; the bar reads against that ceiling.
          fraction={temperature / 100}
          level={machineProblemLevel(health, "heat")}
        />
      ) : null}
      {battery !== null ? (
        <Meter
          label={m(msg({ context: "machine load row label" })`Battery`)}
          value={
            battery.charging
              ? m(msg`${{ percent: battery.percent }}%, charging`)
              : formatPercent(battery.percent / 100, 0, locale)
          }
          fraction={battery.percent / 100}
          level={machineProblemLevel(health, "battery")}
        />
      ) : null}
    </GroupedSection>
  );
}

function MachineHistory(props: {
  readonly snapshot: MachineSnapshot;
  readonly health: MachineHealth;
  readonly since: number;
  readonly points: ReadonlyArray<MachineHistoryPoint>;
}) {
  const m = useMessages();
  const { since, points } = props;
  const totalBytes = props.snapshot.memory.totalBytes;
  return (
    <GroupedSection title={m(msg({ context: "section title, charts of recent load" })`Last hour`)}>
      <HistoryBars
        label={m(msg({ context: "machine load row label" })`CPU`)}
        level={machineProblemLevel(props.health, "cpu")}
        since={since}
        points={points.map((point) => ({ at: point.sampledAt, value: point.cpuUtilization }))}
      />
      {totalBytes > 0 ? (
        <HistoryBars
          label={m(msg({ context: "machine load row label" })`Memory`)}
          level={machineProblemLevel(props.health, "memory")}
          since={since}
          points={points.map((point) => ({
            at: point.sampledAt,
            value: point.memoryUsedBytes / totalBytes,
          }))}
        />
      ) : null}
    </GroupedSection>
  );
}

/** The highest value in each minute of the hour, or null for a minute without a sample. */
function historySlots(
  since: number,
  points: ReadonlyArray<{ readonly at: number; readonly value: number | null }>,
): ReadonlyArray<number | null> {
  const slots: Array<number | null> = Array.from({ length: HISTORY_SLOTS }, () => null);
  for (const point of points) {
    if (point.value === null) continue;
    const slot = Math.min(
      HISTORY_SLOTS - 1,
      Math.max(0, Math.floor(((point.at - since) / HISTORY_WINDOW_MS) * HISTORY_SLOTS)),
    );
    slots[slot] = Math.max(slots[slot] ?? 0, point.value);
  }
  return slots;
}

/** apps/mobile's Sparkline as a bar per minute; Nitro has no SVG view. */
function HistoryBars(props: {
  readonly label: string;
  readonly level: MachineProblemLevel | null;
  readonly since: number;
  readonly points: ReadonlyArray<{ readonly at: number; readonly value: number | null }>;
}) {
  const theme = useTheme();
  const m = useMessages();
  const color = levelColor(theme, props.level) ?? theme.primary;
  const slots = historySlots(props.since, props.points);
  const peak = Math.max(0, ...slots.map((value) => value ?? 0));
  return (
    <View layout={{ gap: 8, paddingLeft: 16, paddingRight: 16, paddingTop: 12, paddingBottom: 12 }}>
      <View layout={{ flexDirection: "row", alignItems: "baseline", gap: 12 }}>
        <Text fontSize={17} color={theme.foreground} layout={{ flex: 1 }}>
          {props.label}
        </Text>
        <Text fontSize={13} color={theme.muted}>
          {m(msg`Peak ${{ percent: percentOf(peak) }}%`)}
        </Text>
      </View>
      <View
        layout={{ height: HISTORY_HEIGHT, flexDirection: "row", alignItems: "flex-end", gap: 1 }}
      >
        {slots.map((value, index) => (
          <View
            // oxlint-disable-next-line react/no-array-index-key -- fixed minutes of the hour
            key={index}
            layout={{
              flex: 1,
              height: value === null ? 0 : Math.max(1, percentOf(value) * (HISTORY_HEIGHT / 100)),
            }}
            style={{ background: color, cornerRadius: 1 }}
          />
        ))}
      </View>
    </View>
  );
}

function ProcessSection(props: {
  readonly title: string;
  readonly groups: ReadonlyArray<MachineProcessGroup>;
  readonly value: (group: MachineProcessGroup) => string;
}) {
  return (
    <GroupedSection title={props.title}>
      {props.groups.slice(0, TOP_PROCESSES).map((group) => (
        <FactRow
          key={group.name}
          label={group.count > 1 ? `${group.name} ×${group.count}` : group.name}
          value={props.value(group)}
        />
      ))}
    </GroupedSection>
  );
}

function MachineSlowSections({ slow }: { readonly slow: NonNullable<MachineCard["slow"]> }) {
  const theme = useTheme();
  const m = useMessages();
  const locale = useFormattingLocale();
  const nowMs = useNowMinuteMs();
  const failed = slow.services?.failedUnits ?? [];
  const watched = (slow.services?.watched ?? []).filter(
    (service) => !failed.includes(service.unit),
  );
  const containers = slow.containers ?? [];
  const devServers = slow.devServers ?? [];
  const worktrees = slow.worktrees ?? [];
  const caches = slow.caches ?? [];
  // One page block; the sections inside keep the page's gap between them.
  return (
    <View layout={{ gap: 24 }}>
      {failed.length > 0 || watched.length > 0 ? (
        <Section key="services">
          <GroupedSection title={m(msg`Services`)}>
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
                level={
                  service.state === "failed" || service.state === "inactive" ? "warning" : null
                }
              />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
      {containers.length > 0 ? (
        <Section key="containers">
          <GroupedSection title={m(msg`Containers`)}>
            {containers.map((container) => (
              <FactRow
                key={container.name}
                label={container.name}
                value={machineStateLabel(container.state, m)}
                level={container.state === "restarting" ? "warning" : null}
              />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
      {devServers.length > 0 ? (
        <Section key="dev-servers">
          <GroupedSection title={m(msg`Dev servers`)}>
            {devServers.map((server) => (
              <FactRow key={server.url} label={server.name} value={server.url} />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
      {worktrees.length > 0 ? (
        <Section key="worktrees">
          <GroupedSection title={m(msg`Worktrees`)}>
            {worktrees.map((worktree) => (
              <View
                key={worktree.path}
                layout={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 12,
                  minHeight: 56,
                  paddingLeft: 16,
                  paddingRight: 16,
                  paddingTop: 12,
                  paddingBottom: 12,
                }}
              >
                <View layout={{ flex: 1, gap: 2 }}>
                  <Text fontSize={17} color={theme.foreground} numberOfLines={1}>
                    {shortMachinePath(worktree.path)}
                  </Text>
                  <Text fontSize={13} color={theme.muted} numberOfLines={1}>
                    {m(
                      msg`Changed ${{
                        time: formatCompactRelativeTime(
                          new Date(worktree.modifiedAt).toISOString(),
                          m,
                          nowMs,
                        ),
                      }}`,
                    )}
                  </Text>
                </View>
                <Text fontSize={13} color={theme.muted}>
                  {machineBytes(worktree.uniqueBytes, locale)}
                </Text>
              </View>
            ))}
          </GroupedSection>
        </Section>
      ) : null}
      {caches.length > 0 ? (
        <Section key="caches">
          <GroupedSection title={m(msg`Caches`)}>
            {caches.map((cache) => (
              <FactRow
                key={cache.path}
                label={machineCacheLabel(cache, m)}
                value={machineBytes(cache.bytes, locale)}
              />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
    </View>
  );
}
