import type {
  MachineHealthLevel,
  MachineProblemLevel,
} from "@t3tools/client-runtime/machine-presentation";

import {
  CircleAlertIcon,
  CircleCheckIcon,
  ClockIcon,
  MinusIcon,
  TriangleAlertIcon,
  WifiOffIcon,
} from "~/lib/icons";
import { cn } from "../../lib/utils";
import type { UsageTone } from "../chat/ThreadDetailsUsage";

/** Text and bar colours of a problem; a value without one keeps its own. */
export const LEVEL_TEXT_CLASS: Record<MachineProblemLevel, string> = {
  critical: "text-error-foreground",
  warning: "text-warning-foreground",
};

export const LEVEL_BAR_CLASS: Record<MachineProblemLevel, string> = {
  critical: "bg-error",
  warning: "bg-warning",
};

export const levelTone = (level: MachineProblemLevel | null): UsageTone =>
  level === "critical" ? "error" : level;

// A different shape per level, so none of them depends on its colour.
const LEVEL_ICON = {
  critical: [CircleAlertIcon, LEVEL_TEXT_CLASS.critical],
  warning: [TriangleAlertIcon, LEVEL_TEXT_CLASS.warning],
  good: [CircleCheckIcon, "text-success"],
  offline: [WifiOffIcon, "text-muted-foreground"],
  connecting: [ClockIcon, "text-muted-foreground"],
  unknown: [MinusIcon, "text-muted-foreground"],
} as const satisfies Record<MachineHealthLevel, unknown>;

export function LevelIcon(props: {
  readonly level: MachineHealthLevel;
  readonly className?: string;
  /** Read out where no text beside the icon says the same. */
  readonly label?: string;
}) {
  const [Icon, colorClassName] = LEVEL_ICON[props.level];
  return (
    <Icon
      className={cn("size-3.5 shrink-0", colorClassName, props.className)}
      {...(props.label === undefined
        ? { "aria-hidden": true }
        : { role: "img", "aria-label": props.label })}
    />
  );
}
