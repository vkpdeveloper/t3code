import {
  cpuFraction,
  machineDotState,
  machineSnapshot,
  machineSummary,
  memoryFraction,
  percentOf,
} from "@t3tools/client-runtime/machine-presentation";
import type { EnvironmentMachineKind } from "@t3tools/contracts";
import { StackActions, useNavigation } from "@react-navigation/native";
import { useGT, useMessages } from "gt-react-native";
import { memo, use, type ReactNode } from "react";
import { Platform, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useResolveClassNames } from "uniwind";

import { EnvironmentMachineSymbol } from "../../components/EnvironmentMachineSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { SymbolView } from "../../components/ui/AppSymbol";
import { ListSection } from "../../components/ui/ListSection";
import { RowPressable } from "../../components/ui/RowPressable";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { useIsFocusedWhile } from "../../lib/useIsFocusedWhile";
import { NativeWorkspaceTabActivityContext } from "../../native/v5-workspace-context";
import { useMachines } from "../../state/machines";
import {
  ConnectionStatusDot,
  type ConnectionStatusDotState,
} from "../connection/ConnectionStatusDot";
import { SettingsScreen } from "../settings/components/SettingsScreen";

const MAX_CONTENT_WIDTH = 720;

/** The Machines tab: every machine this device can see, once each. */
export function MachinesScreen(props: { readonly headerTrailing?: ReactNode }) {
  const gt = useGT();
  const m = useMessages();
  const insets = useSafeAreaInsets();
  const tabActivity = use(NativeWorkspaceTabActivityContext);
  const headerOnly = tabActivity?.headerOnly === true;
  const tabActive = (tabActivity?.active ?? true) && !headerOnly;
  // Retained while another tab or a pushed page shows; servers stop their SSH work once it hides.
  const visible = useIsFocusedWhile(tabActive) && tabActive;
  const { ready, entries } = useMachines(visible);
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
          <View className="w-full self-center" style={{ maxWidth: MAX_CONTENT_WIDTH }}>
            {entries.length === 0 ? (
              ready ? (
                <Text className="py-16 text-center text-base text-foreground-muted">
                  {gt`Connect an environment to see your machines.`}
                </Text>
              ) : null
            ) : (
              <ListSection>
                {entries.map((entry) => {
                  const snapshot = machineSnapshot(entry);
                  const cpu = snapshot === null ? null : cpuFraction(snapshot);
                  const memory = snapshot === null ? null : memoryFraction(snapshot);
                  return (
                    <MachineRow
                      key={entry.key}
                      machineKey={entry.key}
                      label={entry.label}
                      machineKind={entry.machineKind}
                      dot={machineDotState(entry)}
                      summary={machineSummary(entry, m)}
                      cpuPercent={cpu === null ? null : percentOf(cpu)}
                      memoryPercent={memory === null ? null : percentOf(memory)}
                    />
                  );
                })}
              </ListSection>
            )}
          </View>
        </ScreenScrollView>
      )}
    </SettingsScreen>
  );
}

// Plain props, so a sample from one machine re-renders only its row.
const MachineRow = memo(function MachineRow(props: {
  readonly machineKey: string;
  readonly label: string;
  readonly machineKind: EnvironmentMachineKind;
  readonly dot: ConnectionStatusDotState;
  readonly summary: string;
  readonly cpuPercent: number | null;
  readonly memoryPercent: number | null;
}) {
  const gt = useGT();
  const navigation = useNavigation();
  const rippleStyle = useResolveClassNames("bg-subtle-strong");
  const load = [
    props.cpuPercent === null ? null : gt`CPU ${{ percent: props.cpuPercent }}%`,
    props.memoryPercent === null
      ? null
      : gt({
          context: "short label, share of memory in use",
        })`RAM ${{ percent: props.memoryPercent }}%`,
  ].filter((line) => line !== null);
  return (
    <RowPressable
      accessibilityRole="button"
      accessibilityLabel={[props.label, props.summary, ...load].join(", ")}
      onPress={() =>
        navigation.dispatch(StackActions.push("Machine", { machineKey: props.machineKey }))
      }
      android_ripple={{ color: rippleStyle.backgroundColor }}
      unstable_pressDelay={Platform.OS === "android" ? 50 : undefined}
      className="bg-grouped-card"
    >
      <View className="min-h-16 flex-row items-center gap-3 px-4 py-3">
        <View className="size-6 items-center justify-center">
          <EnvironmentMachineSymbol
            kind={props.machineKind}
            size={Platform.OS === "android" ? 24 : 22}
            tintColorClassName="accent-icon"
          />
        </View>
        <View className="min-w-0 flex-1 gap-0.5">
          <View className="flex-row items-center gap-1">
            <Text textRole="body" className="shrink text-foreground" numberOfLines={1}>
              {props.label}
            </Text>
            <ConnectionStatusDot state={props.dot} pulse={false} size={8} />
          </View>
          <Text textRole="footnote" className="text-foreground-muted" numberOfLines={1}>
            {props.summary}
          </Text>
        </View>
        {load.length > 0 ? (
          <View className="items-end">
            {load.map((line) => (
              <Text key={line} textRole="label" className="tabular-nums text-foreground-muted">
                {line}
              </Text>
            ))}
          </View>
        ) : null}
        <SymbolView
          name="chevron.right"
          size={12}
          tintColorClassName="accent-icon-subtle"
          type="monochrome"
        />
      </View>
    </RowPressable>
  );
});
