import type * as React from "react";

import { shortcutLabelKeys } from "~/keybindings";
import { cn } from "~/lib/utils";

function Kbd({
  className,
  variant = "default",
  ...props
}: React.ComponentProps<"kbd"> & {
  /** `outline` draws a physical key, so the hint stays distinct inside surrounding text. */
  variant?: "default" | "outline";
}) {
  return (
    <kbd
      className={cn(
        "pointer-events-none inline-flex h-[18px] min-w-[18px] select-none items-center justify-center gap-0.5 rounded-[4px] px-1 font-medium font-sans text-2xs text-muted-foreground/80 [&_svg:not([class*='size-'])]:size-3",
        variant === "outline"
          ? "border border-b-2 border-foreground/15 px-1.5"
          : "border border-foreground/10 bg-transparent",
        className,
      )}
      data-slot="kbd"
      {...props}
    />
  );
}

function KbdGroup({ className, ...props }: React.ComponentProps<"kbd">) {
  return (
    <kbd
      className={cn("inline-flex items-center gap-1", className)}
      data-slot="kbd-group"
      {...props}
    />
  );
}

/** A shortcut label such as "⇧⌘X" or "Ctrl+Shift+X", drawn as one key cap per key. */
function ShortcutKeys({ label, ...props }: React.ComponentProps<"kbd"> & { label: string }) {
  const keys = shortcutLabelKeys(label);
  return (
    <KbdGroup {...props}>
      {keys.map((key, index) => (
        <Kbd key={index === keys.length - 1 ? "key" : key}>{key}</Kbd>
      ))}
    </KbdGroup>
  );
}

export { Kbd, KbdGroup, ShortcutKeys };
