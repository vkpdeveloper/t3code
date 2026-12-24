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
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import type {
  MachineCache,
  MachineCard,
  MachineHistoryPoint,
  MachineProcessGroup,
  MachineSnapshot,
} from "@t3tools/contracts/machineAgent";
import type { HostPressureLevel } from "@t3tools/contracts/resourceTelemetry";
import { formatBytes } from "@t3tools/shared/formatBytes";
import { msg } from "gt-i18n";
import type { ReactNode } from "react";
import { useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { type MessageResolver, useMessages } from "../../i18n/messages.ts";
import type { MachinesRoutes } from "../../routes.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { type Theme, useTheme } from "../../ui/theme.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { StatusDot } from "../settings/EnvironmentRows.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { type MachineListEntry, useMachines } from "./machines.ts";

const MAX_CONTENT_WIDTH = 720;
const TOP_PROCESSES = 5;
const HISTORY_WINDOW_MS = 60 * 60 * 1000;
const HISTORY_SLOTS = 60;
const HISTORY_HEIGHT = 40;

const shortPath = (path: string) => path.split("/").filter(Boolean).slice(-2).join("/");
const unitName = (unit: string) => unit.replace(/\.service$/, "");

function pressureColor(theme: Theme, level: HostPressureLevel): string {
  switch (level) {
    case "none":
      return theme.primary;
    case "elevated":
      return theme.warningForeground;
    case "severe":
      return theme.danger;
  }
}

/** apps/mobile's MachineRouteScreen: one machine, read-only, what it runs and how loaded it is. */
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

function MachineBody({ entry }: { readonly entry: MachineListEntry }) {
  const m = useMessages();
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
      <Section key="facts">
        <MachineFacts entry={entry} snapshot={snapshot} />
      </Section>
      {snapshot !== null && card !== null ? (
        <>
          <Section key="load">
            <MachineLoad card={card} snapshot={snapshot} />
          </Section>
          {recent.length >= 2 ? (
            <Section key="history">
              <MachineHistory snapshot={snapshot} since={since} points={recent} />
            </Section>
          ) : null}
          {snapshot.topByCpu.length > 0 ? (
            <Section key="cpu">
              <ProcessSection
                title={m(msg`Top CPU`)}
                groups={snapshot.topByCpu}
                // Share of one core, as top and Activity Monitor show it.
                value={(group) => `${Math.round(group.cpuCores * 100)}%`}
              />
            </Section>
          ) : null}
          {snapshot.topByMemory.length > 0 ? (
            <Section key="memory">
              <ProcessSection
                title={m(msg`Top memory`)}
                groups={snapshot.topByMemory}
                value={(group) => formatBytes(group.memoryBytes)}
              />
            </Section>
          ) : null}
          {card.slow ? <MachineSlowSections slow={card.slow} /> : null}
        </>
      ) : null}
    </ScrollPage>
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
  readonly leading?: ReactNode;
  readonly tone?: "warning";
}) {
  const theme = useTheme();
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 12,
        minHeight: 48,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 12,
        paddingBottom: 12,
      }}
    >
      <Text fontSize={17} color={theme.foreground} numberOfLines={1} layout={{ flexShrink: 1 }}>
        {props.label}
      </Text>
      {/* Process and container names can be long; the value must stay readable beside them. */}
      <View
        layout={{
          flex: 1,
          minWidth: "30%",
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "flex-end",
          gap: 6,
        }}
      >
        {props.leading}
        <Text
          fontSize={17}
          color={props.tone === "warning" ? theme.warningForeground : theme.muted}
          textAlign="end"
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
      <FactRow
        label={m(msg`Status`)}
        leading={<StatusDot phase={machineDotState(entry)} />}
        value={machineStatusLabel(entry, m)}
      />
      {card?.osName ? <FactRow label={m(msg`System`)} value={card.osName} /> : null}
      {snapshot !== null ? (
        <FactRow
          label={m(msg({ context: "how long a computer has been running" })`Uptime`)}
          value={uptimeLabel(snapshot, m)}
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
  readonly level: HostPressureLevel;
}) {
  const theme = useTheme();
  return (
    <View layout={{ gap: 8, paddingLeft: 16, paddingRight: 16, paddingTop: 12, paddingBottom: 12 }}>
      <View layout={{ flexDirection: "row", alignItems: "baseline", gap: 12 }}>
        <Text fontSize={17} color={theme.foreground} numberOfLines={1} layout={{ flex: 1 }}>
          {props.label}
        </Text>
        <Text fontSize={13} color={theme.muted}>
          {props.value}
        </Text>
      </View>
      {props.fraction === null ? null : (
        <View
          layout={{ height: 6, overflow: "hidden" }}
          style={{ background: theme.subtleStrong, cornerRadius: 3 }}
        >
          <View
            layout={{ height: 6, width: `${percentOf(props.fraction)}%` }}
            style={{ background: pressureColor(theme, props.level), cornerRadius: 3 }}
          />
        </View>
      )}
    </View>
  );
}

function MachineLoad(props: { readonly card: MachineCard; readonly snapshot: MachineSnapshot }) {
  const m = useMessages();
  const { snapshot } = props;
  const pressure = props.card.pressure;
  const { memory, battery } = snapshot;
  const cpu = cpuFraction(snapshot);
  const temperature = snapshot.cpuTemperatureCelsius;
  const throttled = snapshot.thermalThrottled === true;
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
        level={pressure?.cpu ?? "none"}
      />
      <Meter
        label={m(msg({ context: "machine load row label" })`Memory`)}
        value={`${formatBytes(memoryUsedBytes(snapshot))} / ${formatBytes(memory.totalBytes)}`}
        fraction={memoryFraction(snapshot)}
        level={pressure?.memory ?? "none"}
      />
      {memory.swapTotalBytes > 0 ? (
        <Meter
          label={m(msg({ context: "machine load row label" })`Swap`)}
          value={`${formatBytes(memory.swapUsedBytes)} / ${formatBytes(memory.swapTotalBytes)}`}
          fraction={memory.swapUsedBytes / memory.swapTotalBytes}
          level="none"
        />
      ) : null}
      {snapshot.disks.map((disk) => (
        <Meter
          key={disk.mount}
          label={disk.label ?? disk.mount}
          value={m(
            msg`${{ size: formatBytes(disk.freeBytes) }} free of ${{ total: formatBytes(disk.totalBytes) }}`,
          )}
          fraction={disk.totalBytes > 0 ? 1 - disk.freeBytes / disk.totalBytes : null}
          level={disk.isT3Storage ? (pressure?.disk ?? "none") : "none"}
        />
      ))}
      {temperature !== null ? (
        <Meter
          label={m(msg({ context: "machine load row label" })`Temperature`)}
          value={
            throttled
              ? m(msg`${{ degrees: temperature }} °C, slowing the CPU`)
              : `${temperature} °C`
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
          label={m(msg({ context: "machine load row label" })`Battery`)}
          value={
            battery.charging
              ? m(msg`${{ percent: battery.percent }}%, charging`)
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
    </GroupedSection>
  );
}

function MachineHistory(props: {
  readonly snapshot: MachineSnapshot;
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
        since={since}
        points={points.map((point) => ({ at: point.sampledAt, value: point.cpuUtilization }))}
      />
      {totalBytes > 0 ? (
        <HistoryBars
          label={m(msg({ context: "machine load row label" })`Memory`)}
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
  readonly since: number;
  readonly points: ReadonlyArray<{ readonly at: number; readonly value: number | null }>;
}) {
  const theme = useTheme();
  const m = useMessages();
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
            style={{ background: theme.primary, cornerRadius: 1 }}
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

function cacheLabel(cache: MachineCache, m: MessageResolver): string {
  return cache.kind === "cargo-target"
    ? m(msg`Cargo build in ${{ name: shortPath(cache.path.replace(/\/target$/, "")) }}`)
    : {
        bun: "Bun",
        pnpm: "pnpm",
        npm: "npm",
        "cargo-registry": m(msg`Cargo registry`),
        playwright: "Playwright",
      }[cache.kind];
}

function MachineSlowSections({ slow }: { readonly slow: NonNullable<MachineCard["slow"]> }) {
  const theme = useTheme();
  const m = useMessages();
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
                value={m(msg`Failed`)}
                tone="warning"
              />
            ))}
            {watched.map((service) => (
              <FactRow
                key={`${service.scope}:${service.unit}`}
                label={unitName(service.unit)}
                value={service.state}
                {...(service.state === "active" ? {} : { tone: "warning" as const })}
              />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
      {containers.length > 0 ? (
        <Section key="containers">
          <GroupedSection title={m(msg`Containers`)}>
            {containers.map((container) => (
              <FactRow key={container.name} label={container.name} value={container.state} />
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
                    {shortPath(worktree.path)}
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
                  {worktree.uniqueBytes === worktree.totalBytes
                    ? formatBytes(worktree.totalBytes)
                    : m(
                        msg`${{ unique: formatBytes(worktree.uniqueBytes) }} of ${{ total: formatBytes(worktree.totalBytes) }}`,
                      )}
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
                label={cacheLabel(cache, m)}
                value={formatBytes(cache.bytes)}
              />
            ))}
          </GroupedSection>
        </Section>
      ) : null}
    </View>
  );
}
