import type { MachineHealthLevel } from "@t3tools/client-runtime/machine-presentation";

import { Icon } from "../../ui/Icon.tsx";
import { type Theme, useTheme } from "../../ui/theme.ts";

/** The colour of a problem at this level; null where there is none. */
export function levelColor(theme: Theme, level: MachineHealthLevel | null): string | null {
  switch (level) {
    case "critical":
      return theme.danger;
    case "warning":
      return theme.warningForeground;
    default:
      return null;
  }
}

// Each shape differs too, so the verdict never rests on colour alone.
const LEVEL_SYMBOL: Record<MachineHealthLevel, string> = {
  critical: "exclamationmark.circle.fill",
  warning: "exclamationmark.triangle.fill",
  good: "checkmark.circle.fill",
  offline: "wifi.slash",
  connecting: "clock",
  unknown: "minus.circle",
};

export function LevelIcon(props: { readonly level: MachineHealthLevel; readonly size: number }) {
  const theme = useTheme();
  const { level } = props;
  const color = level === "good" ? theme.online : (levelColor(theme, level) ?? theme.iconMuted);
  return <Icon name={LEVEL_SYMBOL[level]} size={props.size} color={color} />;
}
