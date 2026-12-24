import type {
  MachineHealthLevel,
  MachineProblemLevel,
} from "@t3tools/client-runtime/machine-presentation";

import { SymbolView, type AppSymbolName } from "../../components/ui/AppSymbol";

/** Text and bar colours of a problem; a value without one keeps its own. */
export const LEVEL_TEXT_CLASS: Record<MachineProblemLevel, string> = {
  critical: "text-danger-foreground",
  warning: "text-warning-foreground",
};

export const LEVEL_BAR_CLASS: Record<MachineProblemLevel, string> = {
  critical: "bg-danger-foreground",
  warning: "bg-warning-foreground",
};

export function levelTextClass(level: MachineHealthLevel | null, fallback: string): string {
  return level === "critical" || level === "warning" ? LEVEL_TEXT_CLASS[level] : fallback;
}

// A different shape per level, so none of them depends on its colour.
const LEVEL_SYMBOL: Record<MachineHealthLevel, readonly [AppSymbolName, string]> = {
  critical: ["exclamationmark.circle.fill", "accent-danger-foreground"],
  warning: ["exclamationmark.triangle", "accent-warning-foreground"],
  good: ["checkmark.circle.fill", "accent-emerald-500"],
  offline: ["wifi.slash", "accent-icon-muted"],
  connecting: ["clock", "accent-icon-muted"],
  unknown: ["minus", "accent-icon-muted"],
};

export function LevelIcon(props: { readonly level: MachineHealthLevel; readonly size: number }) {
  const [name, tintColorClassName] = LEVEL_SYMBOL[props.level];
  return (
    <SymbolView
      name={name}
      size={props.size}
      tintColorClassName={tintColorClassName}
      type="monochrome"
    />
  );
}
