import {
  cpuFraction,
  machineDotState,
  machineSnapshot,
  machineSummary,
  memoryFraction,
  percentOf,
  type MachineDotState,
} from "@t3tools/client-runtime/machine-presentation";
import type { EnvironmentMachineKind } from "@t3tools/contracts";
import { msg } from "gt-i18n";
import { memo, useSyncExternalStore } from "react";
import { Platform } from "nitro-ui-core";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { MachinesRoutes } from "../../routes.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useSafeArea } from "../../ui/safeArea.ts";
import { useTheme } from "../../ui/theme.ts";
import { MACHINE_SYMBOLS, StatusDot } from "../settings/EnvironmentRows.tsx";
import { useMachines } from "./machines.ts";

const MAX_CONTENT_WIDTH = 720;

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
  const insets = useSafeArea("bottom");
  // Servers stop their SSH work once the tab hides or a machine page covers it.
  const { ready, entries } = useMachines(useIsFocused());
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{
          text: m(msg({ context: "screen title, list of the user's computers" })`Machines`),
        }}
        railCompose
      />
      <ScrollPage
        paddingHorizontal={20}
        paddingTop={16}
        paddingBottom={Platform.OS === "android" ? insets.bottom + 88 : 18}
      >
        {entries.length === 0 ? (
          ready ? (
            <Text
              key="empty"
              fontSize={16}
              color={theme.muted}
              textAlign="center"
              numberOfLines={0}
              layout={{ paddingTop: 64, paddingBottom: 64 }}
            >
              {m(msg`Connect an environment to see your machines.`)}
            </Text>
          ) : null
        ) : (
          <View key="machines" layout={{ width: "100%", maxWidth: MAX_CONTENT_WIDTH }}>
            <GroupedSection>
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
            </GroupedSection>
          </View>
        )}
      </ScrollPage>
    </View>
  );
}

// Plain props, so a sample from one machine re-renders only its row.
const MachineRow = memo(function MachineRow(props: {
  readonly machineKey: string;
  readonly label: string;
  readonly machineKind: EnvironmentMachineKind;
  readonly dot: MachineDotState;
  readonly summary: string;
  readonly cpuPercent: number | null;
  readonly memoryPercent: number | null;
}) {
  const theme = useTheme();
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<MachinesRoutes>>();
  const load = [
    props.cpuPercent === null ? null : m(msg`CPU ${{ percent: props.cpuPercent }}%`),
    props.memoryPercent === null
      ? null
      : m(
          msg({
            context: "short label, share of memory in use",
          })`RAM ${{ percent: props.memoryPercent }}%`,
        ),
  ].filter((line) => line !== null);
  return (
    <Pressable onPress={() => navigation.push("Machine", { machineKey: props.machineKey })}>
      <View
        layout={{
          flexDirection: "row",
          alignItems: "center",
          gap: 12,
          minHeight: 64,
          paddingLeft: 16,
          paddingRight: 16,
          paddingTop: 12,
          paddingBottom: 12,
        }}
      >
        <Icon name={MACHINE_SYMBOLS[props.machineKind]} size={22} color={theme.icon} />
        <View layout={{ flex: 1, gap: 2 }}>
          <View layout={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
            <Text
              fontSize={17}
              color={theme.foreground}
              numberOfLines={1}
              layout={{ flexShrink: 1 }}
            >
              {props.label}
            </Text>
            <StatusDot phase={props.dot} />
          </View>
          <Text fontSize={13} color={theme.muted} numberOfLines={1}>
            {props.summary}
          </Text>
        </View>
        {load.length > 0 ? (
          <View layout={{ alignItems: "flex-end" }}>
            {load.map((line) => (
              <Text key={line} fontSize={12} color={theme.muted}>
                {line}
              </Text>
            ))}
          </View>
        ) : null}
        <Icon name="chevron.right" size={12} color={theme.iconMuted} />
      </View>
    </Pressable>
  );
});
