import {
  machineHealthLabel,
  type MachineHealthLevel,
  machineProblemTitle,
  machineSilenceLabel,
  type MachineVital,
  machineVitals,
} from "@t3tools/client-runtime/machine-presentation";
import type { MachineListEntry } from "@t3tools/client-runtime/state/machines";
import { formatPercent } from "@t3tools/shared/usageFormat";
import { StackActions, useNavigation } from "@react-navigation/native";
import { useGT, useMessages } from "gt-react-native";
import { memo, use, type ReactNode } from "react";
import { View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useResolveClassNames } from "uniwind";
import { EnvironmentMachineSymbol } from "../../components/EnvironmentMachineSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { SymbolView } from "../../components/ui/AppSymbol";
import { ListSection } from "../../components/ui/ListSection";
import { RowPressable } from "../../components/ui/RowPressable";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { cn } from "../../lib/cn";
import { useIsFocusedWhile } from "../../lib/useIsFocusedWhile";
import { NativeWorkspaceTabActivityContext } from "../../native/v5-workspace-context";
import { useMachines } from "../../state/machines";
import { SettingsScreen } from "../settings/components/SettingsScreen";
import { LEVEL_BAR_CLASS, LevelIcon, levelTextClass } from "./machineLevel";

const MAX_CONTENT_WIDTH = 720;
const ROW_PROBLEMS = 2;

/** The Machines tab: every machine this device can see, once each. */
export function MachinesScreen(props: { readonly headerTrailing?: ReactNode }) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  const tabActivity = use(NativeWorkspaceTabActivityContext);
  const headerOnly = tabActivity?.headerOnly === true;
  const tabActive = (tabActivity?.active ?? true) && !headerOnly;
  // Retained while another tab or a pushed page shows; servers stop their SSH work once it hides.
  const visible = useIsFocusedWhile(tabActive) && tabActive;
  const { ready, entries, groups } = useMachines(visible);
  const sections = [
    {
      key: "attention",
      title: gt({ context: "section title, machines with problems" })`Needs attention`,
      entries: groups.attention,
    },
    {
      key: "healthy",
      title: gt({ context: "section title, machines without problems" })`Healthy`,
      entries: groups.healthy,
    },
    {
      key: "silent",
      title: gt({ context: "health of a computer" })`No live data`,
      entries: groups.silent,
    },
  ].filter((section) => section.entries.length > 0);
  return (
    <SettingsScreen
      title={gt({ context: "screen title, list of the user's computers" })`Machines`}
      trailing={props.headerTrailing}
      workspaceRoot
    >
      {headerOnly ? null : (
        <ScreenScrollView
          contentInsetAdjustmentBehavior="automatic"
          showsVerticalScrollIndicator={false}
          className="flex-1"
          contentContainerClassName="px-5 pt-4"
          contentContainerStyle={{ paddingBottom: Math.max(insets.bottom, 18) + 18 }}
        >
          <View className="w-full gap-6 self-center" style={{ maxWidth: MAX_CONTENT_WIDTH }}>
            {entries.length === 0 && ready ? (
              <Text className="py-16 text-center text-base text-foreground-muted">
                {gt`Connect an environment to see your machines.`}
              </Text>
            ) : null}
            {sections.map((section) => (
              <ListSection key={section.key} title={section.title}>
                {section.entries.map((entry) => (
                  <MachineRow key={entry.key} entry={entry} />
                ))}
              </ListSection>
            ))}
          </View>
        </ScreenScrollView>
      )}
    </SettingsScreen>
  );
}

// An entry keeps its identity until its machine changes, so a sample re-renders only its row.
const MachineRow = memo(function MachineRow({ entry }: { readonly entry: MachineListEntry }) {
  const gt = useGT();
  const m = useMessages();
  const locale = useFormattingLocale();
  const navigation = useNavigation();
  const rippleStyle = useResolveClassNames("bg-subtle-strong");
  const { health } = entry;
  const level = health.problems[0]?.level ?? null;
  const vitals = machineVitals(entry, health);
  const notes = health.problems.map((problem) => ({
    key: problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind,
    level: problem.level as MachineHealthLevel,
    text: machineProblemTitle(problem, m, locale),
  }));
  const hidden = notes.length - ROW_PROBLEMS;
  const silence =
    health.silence === null
      ? null
      : [
          machineSilenceLabel(health.silence, m),
          entry.via === null ? null : gt`via ${{ name: entry.via.label }}`,
        ]
          .filter((part) => part !== null)
          .join(" · ");
  const columns =
    vitals === null
      ? []
      : [
          {
            key: "cpu",
            label: gt({ context: "machine load row label" })`CPU`,
            vital: vitals.cpu,
          },
          {
            key: "memory",
            label: gt({ context: "short label for a computer's memory" })`RAM`,
            vital: vitals.memory,
          },
          {
            key: "disk",
            label: gt({ context: "machine load row label" })`Disk`,
            vital: vitals.disk,
          },
        ];
  return (
    <RowPressable
      accessibilityRole="button"
      accessibilityLabel={[
        entry.label,
        ...(silence === null ? [machineHealthLabel(health.level, m)] : [silence]),
        ...notes.map((note) => note.text),
        ...columns.flatMap(({ label, vital }) =>
          vital.percent === null
            ? []
            : [`${label} ${formatPercent(vital.percent / 100, 0, locale)}`],
        ),
      ].join(", ")}
      onPress={() => navigation.dispatch(StackActions.push("Machine", { machineKey: entry.key }))}
      android_ripple={{ color: rippleStyle.backgroundColor }}
      interactionClassName="bg-foreground/5"
      className="bg-grouped-card"
    >
      <View className="flex-row gap-3 px-4 py-3.5">
        <View
          className={cn(
            "size-9 items-center justify-center rounded-xl",
            level === "critical" ? "bg-danger" : level === "warning" ? "bg-warning" : "bg-subtle",
          )}
        >
          <EnvironmentMachineSymbol
            kind={entry.machineKind}
            size={20}
            tintColorClassName={
              level === "critical"
                ? "accent-danger-foreground"
                : level === "warning"
                  ? "accent-warning-foreground"
                  : vitals === null
                    ? "accent-icon-muted"
                    : "accent-icon"
            }
          />
        </View>
        <View className="min-w-0 flex-1 justify-center gap-2">
          <View className="gap-1">
            <View className="flex-row items-center gap-1.5">
              <Text textRole="body" className="shrink font-t3-medium" numberOfLines={3}>
                {entry.label}
              </Text>
              {health.level === "good" ? <LevelIcon level="good" size={14} /> : null}
            </View>
            {notes.slice(0, ROW_PROBLEMS).map((note) => (
              <RowNote key={note.key} level={note.level} text={note.text} />
            ))}
            {hidden > 0 ? (
              <Text textRole="footnote" className="pl-5 text-foreground-muted">
                {gt`${{ count: hidden }} more`}
              </Text>
            ) : null}
            {silence === null ? null : <RowNote level={health.level} text={silence} />}
          </View>
          {columns.length === 0 ? null : (
            <View className="flex-row gap-3.5">
              {columns.map((column) => (
                <Vital key={column.key} label={column.label} vital={column.vital} />
              ))}
            </View>
          )}
        </View>
        <View className="h-9 justify-center">
          <SymbolView
            name="chevron.right"
            size={12}
            tintColorClassName="accent-icon-subtle"
            type="monochrome"
          />
        </View>
      </View>
    </RowPressable>
  );
});

function RowNote(props: { readonly level: MachineHealthLevel; readonly text: string }) {
  return (
    <View className="flex-row gap-1.5">
      <View className="pt-0.5">
        <LevelIcon level={props.level} size={14} />
      </View>
      <Text
        textRole="footnote"
        className={cn("min-w-0 flex-1", levelTextClass(props.level, "text-foreground-muted"))}
        numberOfLines={5}
      >
        {props.text}
      </Text>
    </View>
  );
}

/** One of the same three columns in every row, so machines compare at a glance. */
function Vital(props: { readonly label: string; readonly vital: MachineVital }) {
  const locale = useFormattingLocale();
  const { percent, level } = props.vital;
  return (
    <View className="min-w-0 flex-1 justify-end gap-1">
      {/* At a large text size the number goes under its label. */}
      <View className="flex-row flex-wrap justify-between gap-x-1">
        <Text textRole="caption" className="shrink text-foreground-muted" numberOfLines={1}>
          {props.label}
        </Text>
        <Text
          textRole="caption"
          className={cn(
            "tabular-nums",
            level !== null && "font-t3-bold",
            levelTextClass(level, "text-foreground"),
          )}
        >
          {percent === null ? "…" : formatPercent(percent / 100, 0, locale)}
        </Text>
      </View>
      <View className="h-[3px] overflow-hidden rounded-full bg-subtle-strong">
        <View
          className={cn(
            "h-full rounded-full",
            level === null ? "bg-foreground-muted" : LEVEL_BAR_CLASS[level],
          )}
          style={{ width: `${percent ?? 0}%` }}
        />
      </View>
    </View>
  );
}
