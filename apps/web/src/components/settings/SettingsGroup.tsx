import type { ComponentProps } from "react";

import { cn } from "../../lib/utils";

export const SETTINGS_ROW_DIVIDERS =
  "*:not-first:border-t *:not-first:border-hairline [&>[data-slot=settings-row]]:rounded-none";

export function SettingsGroup({
  variant = "grouped",
  divided = true,
  className,
  ...props
}: ComponentProps<"div"> & {
  variant?: "grouped" | "plain";
  divided?: boolean;
}) {
  return (
    <div
      data-slot="settings-group"
      {...props}
      className={cn(
        "relative overflow-visible text-foreground",
        // A group inside a group goes flat: a second card pressed against the first one's
        // edges reads as a double outline, so it keeps only the rules above and below.
        variant === "grouped"
          ? "panel-surface rounded-xl [[data-slot=settings-group]_&]:rounded-none [[data-slot=settings-group]_&]:border-x-0 [[data-slot=settings-group]_&]:border-y-hairline [[data-slot=settings-group]_&]:bg-transparent"
          : "space-y-1",
        variant === "grouped" && divided && SETTINGS_ROW_DIVIDERS,
        className,
      )}
    />
  );
}
