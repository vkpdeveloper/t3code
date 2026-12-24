import { MACHINE_SYMBOLS } from "@t3tools/client-runtime/machine-symbols";
import {
  machineProblemTitle,
  machineSilenceLabel,
  machineVitals,
  type MachineHealthLevel,
  type MachineVital,
} from "@t3tools/client-runtime/machine-presentation";
import type { MachineListEntry } from "@t3tools/client-runtime/state/machines";
import { formatPercent } from "@t3tools/shared/usageFormat";
import { msg } from "gt-i18n";
import { memo, useSyncExternalStore } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";
import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { openAppLink } from "../../navigation/rootNavigation.ts";
import type { MachinesRoutes } from "../../routes.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useListBottomPadding } from "../../ui/bottomInsets.ts";
import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { LevelIcon, levelColor } from "./machineLevel.tsx";
import { useMachines } from "./machines.ts";

const MAX_CONTENT_WIDTH = 720;
const ROW_PROBLEMS = 2;

function useIsFocused(): boolean {
  const navigation = useNavigation();
  return useSyncExternalStore(
    (onChange) => {
      const offFocus = navigation.addListener("focus", onChange);
      const offBlur = navigation.addListener("blur", onChange);
      return () => {
        offFocus();
        offBlur();
      };
    },
    () => navigation.isFocused(),
  );
}

/** apps/mobile's Machines tab: every machine this device can see, once each. */
export function MachinesScreen() {
  const theme = useTheme();
  const m = useMessages();
  const listBottomPadding = useListBottomPadding(18);
  // Servers stop their SSH work once the tab hides or a machine page covers it.
  const { ready, entries, groups } = useMachines(useIsFocused());
  const sections = [
    {
      key: "attention",
      title: m(msg({ context: "section title, machines with problems" })`Needs attention`),
      entries: groups.attention,
    },
    {
      key: "healthy",
      title: m(msg({ context: "section title, machines without problems" })`Healthy`),
      entries: groups.healthy,
    },
    {
      key: "silent",
      title: m(msg({ context: "health of a computer" })`No live data`),
      entries: groups.silent,
    },
  ].filter((section) => section.entries.length > 0);
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{
          text: m(msg({ context: "screen title, list of the user's computers" })`Machines`),
        }}
        railCompose
      />
      <ScrollPage gap={24} paddingHorizontal={20} paddingTop={16} paddingBottom={listBottomPadding}>
        {entries.length === 0 ? (
          ready ? (
            <View
              key="empty"
              layout={{ alignItems: "center", gap: 20, paddingTop: 64, paddingBottom: 64 }}
            >
              <Text fontSize={16} color={theme.muted} textAlign="center" numberOfLines={0}>
                {m(msg`Connect an environment to see your machines.`)}
              </Text>
              <Button
                label={m(msg("Add environment"))}
                tone="primary"
                onPress={() =>
                  openAppLink({ kind: "settings", screen: { name: "AddEnvironment" } })
                }
              />
            </View>
          ) : null
        ) : (
          sections.map((section) => (
            <View
              key={section.key}
              layout={{ width: "100%", maxWidth: MAX_CONTENT_WIDTH, alignSelf: "center" }}
            >
              <GroupedSection title={section.title}>
                {section.entries.map((entry) => (
                  <MachineRow key={entry.key} entry={entry} />
                ))}
              </GroupedSection>
            </View>
          ))
        )}
      </ScrollPage>
    </View>
  );
}

// An entry keeps its identity until its machine changes, so a sample re-renders only its row.
const MachineRow = memo(function MachineRow({ entry }: { readonly entry: MachineListEntry }) {
  const theme = useTheme();
  const m = useMessages();
  const locale = useFormattingLocale();
  const size = useTextRoles();
  const navigation = useNavigation<StackNavigationProp<MachinesRoutes>>();
  const { health } = entry;
  const level = health.problems[0]?.level ?? null;
  const vitals = machineVitals(entry, health);
  const hidden = health.problems.length - ROW_PROBLEMS;
  return (
    <Pressable onPress={() => navigation.push("Machine", { machineKey: entry.key })}>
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
        <View
          layout={{ width: 36, height: 36, alignItems: "center", justifyContent: "center" }}
          style={{
            background:
              level === "critical"
                ? theme.dangerBackground
                : level === "warning"
                  ? theme.warningBackground
                  : theme.subtle,
            cornerRadius: 10,
          }}
        >
          <Icon
            name={MACHINE_SYMBOLS[entry.machineKind]}
            size={20}
            color={levelColor(theme, level) ?? (vitals === null ? theme.iconMuted : theme.icon)}
          />
        </View>
        <View layout={{ flex: 1, gap: 8, justifyContent: "center" }}>
          <View layout={{ gap: 4 }}>
            <View layout={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
              <Text
                fontSize={size("body")}
                fontWeight="medium"
                color={theme.foreground}
                numberOfLines={3}
                layout={{ flexShrink: 1 }}
              >
                {entry.label}
              </Text>
              {health.level === "good" ? <LevelIcon level="good" size={14} /> : null}
            </View>
            {health.problems.slice(0, ROW_PROBLEMS).map((problem) => (
              <RowNote
                key={problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind}
                level={problem.level}
                text={machineProblemTitle(problem, m, locale)}
              />
            ))}
            {hidden > 0 ? (
              <Text fontSize={size("footnote")} color={theme.muted} layout={{ paddingLeft: 20 }}>
                {m(msg`${{ count: hidden }} more`)}
              </Text>
            ) : null}
            {health.silence === null ? null : (
              <RowNote
                level={health.level}
                text={[
                  machineSilenceLabel(health.silence, m),
                  entry.via === null ? null : m(msg`via ${{ name: entry.via.label }}`),
                ]
                  .filter((part) => part !== null)
                  .join(" · ")}
              />
            )}
          </View>
          {vitals === null ? null : (
            <View layout={{ flexDirection: "row", gap: 14 }}>
              <Vital
                label={m(msg({ context: "machine load row label" })`CPU`)}
                vital={vitals.cpu}
              />
              <Vital
                label={m(msg({ context: "short label for a computer's memory" })`RAM`)}
                vital={vitals.memory}
              />
              <Vital
                label={m(msg({ context: "machine load row label" })`Disk`)}
                vital={vitals.disk}
              />
            </View>
          )}
        </View>
        <View layout={{ height: 36, justifyContent: "center" }}>
          <Icon name="chevron.right" size={12} color={theme.iconMuted} />
        </View>
      </View>
    </Pressable>
  );
});

function RowNote(props: { readonly level: MachineHealthLevel; readonly text: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  const { level } = props;
  return (
    <View layout={{ flexDirection: "row", gap: 6 }}>
      <View layout={{ height: size("footnote") + 5, justifyContent: "center" }}>
        <LevelIcon level={level} size={14} />
      </View>
      <Text
        fontSize={size("footnote")}
        color={levelColor(theme, level) ?? theme.muted}
        numberOfLines={5}
        layout={{ flex: 1 }}
      >
        {props.text}
      </Text>
    </View>
  );
}

/** One of the same three columns in every row, so machines compare at a glance. */
function Vital(props: { readonly label: string; readonly vital: MachineVital }) {
  const theme = useTheme();
  const locale = useFormattingLocale();
  const size = useTextRoles();
  const { percent, level } = props.vital;
  const color = levelColor(theme, level);
  return (
    <View layout={{ flex: 1, gap: 4, justifyContent: "flex-end" }}>
      {/* At a large text size the number goes under its label. */}
      <View
        layout={{
          flexDirection: "row",
          flexWrap: "wrap",
          justifyContent: "space-between",
          columnGap: 4,
        }}
      >
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={1}
          layout={{ flexShrink: 1 }}
        >
          {props.label}
        </Text>
        <Text
          fontSize={size("caption")}
          fontWeight={level === null ? "regular" : "semibold"}
          color={color ?? theme.foreground}
        >
          {percent === null ? "…" : formatPercent(percent / 100, 0, locale)}
        </Text>
      </View>
      <View
        layout={{ height: 3, overflow: "hidden" }}
        style={{ background: theme.subtleStrong, cornerRadius: 1.5 }}
      >
        <View
          layout={{ height: 3, width: `${percent ?? 0}%` }}
          style={{ background: color ?? theme.iconMuted, cornerRadius: 1.5 }}
        />
      </View>
    </View>
  );
}
