import type { ComponentProps } from "react";

import { cn } from "~/lib/utils";

function Shell({ className, ...props }: ComponentProps<"div">) {
  return (
    <div
      data-slot="composer-shell"
      className={cn(
        "@container/composer-surface group/composer-surface relative isolate mx-auto w-full max-w-(--chat-content-max-width)",
        "[--chat-composer-drawer-inset:1.375rem] [--chat-composer-glass-surface:var(--card)] [--chat-composer-outline:var(--hairline)]",
        "[html[data-theme-id]_&]:[--chat-composer-glass-surface:var(--app-theme-surface-raised)]",
        className,
      )}
      {...props}
    />
  );
}

// One box: a solid fill and a hairline whose top edge is a touch lighter. No blur, no second outline.
const boxClasses =
  "border border-hairline border-t-hairline-top bg-(--chat-composer-glass-surface) shadow-composer dark:shadow-none";

/**
 * The composer's box. While a banner is attached above it, the box moves to the main surface
 * (see `composerMainSurfaceClassName`) so the banner reads as a tab tucked behind it.
 */
function Host({ className, ...props }: ComponentProps<"div">) {
  return (
    <div
      data-slot="composer-host"
      className={cn(
        "relative z-10 w-full rounded-xl transition-[border-color] duration-150",
        boxClasses,
        "group-has-data-[composer-banner-surface=attached]/composer-surface:border-transparent group-has-data-[composer-banner-surface=attached]/composer-surface:bg-transparent group-has-data-[composer-banner-surface=attached]/composer-surface:shadow-none",
        className,
      )}
      {...props}
    />
  );
}

export function composerMainSurfaceClassName(className?: string) {
  return cn(
    "group relative z-10 rounded-xl",
    // -m-px lays this box over the host's now transparent edge, so the composer does not shift.
    "group-has-data-[composer-banner-surface=attached]/composer-surface:-m-px group-has-data-[composer-banner-surface=attached]/composer-surface:border group-has-data-[composer-banner-surface=attached]/composer-surface:border-hairline group-has-data-[composer-banner-surface=attached]/composer-surface:border-t-hairline-top group-has-data-[composer-banner-surface=attached]/composer-surface:bg-(--chat-composer-glass-surface)",
    "group-has-data-[composer-banner-surface=attached]/composer-surface:**:data-[chat-composer-mobile-collapsed=true]:min-h-[calc(1rem+1px)]",
    className,
  );
}

export const ComposerSurface = { Shell, Host };
