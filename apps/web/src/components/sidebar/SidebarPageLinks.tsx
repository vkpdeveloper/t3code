import { useLocation, useNavigate } from "@tanstack/react-router";
import { T } from "gt-react";
import type { ReactNode } from "react";

import { type AppIcon, CalendarClockIcon, MonitorIcon, SquareKanbanIcon } from "~/lib/icons";
import { useEnvironments } from "../../state/environments";
import { useSidebarMobile } from "../ui/sidebar";

/** Tasks, Automations and Machines as three tiles: icon over label, a count where one is known. */
export function SidebarPageLinks() {
  const { environments } = useEnvironments();
  return (
    <nav className="grid grid-cols-3 gap-1.5">
      <PageTile to="/tasks" icon={SquareKanbanIcon}>
        <T context="sidebar link to the board of Plane work items">Tasks</T>
      </PageTile>
      <PageTile to="/automations" icon={CalendarClockIcon}>
        <T context="sidebar link to scheduled and webhook tasks">Automations</T>
      </PageTile>
      <PageTile to="/machines" icon={MonitorIcon} count={environments.length}>
        <T context="sidebar link to the list of connected computers">Machines</T>
      </PageTile>
    </nav>
  );
}

function PageTile({
  to,
  icon: Icon,
  count,
  children,
}: {
  readonly to: "/tasks" | "/automations" | "/machines";
  readonly icon: AppIcon;
  readonly count?: number;
  readonly children: ReactNode;
}) {
  const navigate = useNavigate();
  const { isMobile, setOpenMobile } = useSidebarMobile();
  const active = useLocation({ select: (location) => location.pathname === to });
  return (
    <button
      type="button"
      aria-current={active ? "page" : undefined}
      onClick={() => {
        if (isMobile) setOpenMobile(false);
        void navigate({ to });
      }}
      className="relative flex h-12 min-w-0 cursor-pointer flex-col items-center justify-center gap-1 rounded-lg border border-sidebar-border bg-sidebar-control-surface px-0.5 text-2xs text-sidebar-muted-foreground outline-none transition-colors duration-150 ease-out hover:border-input/70 hover:text-sidebar-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring aria-[current=page]:border-input/70 aria-[current=page]:bg-sidebar-row-selected aria-[current=page]:text-sidebar-foreground"
    >
      <Icon className="size-4 shrink-0" />
      <span className="max-w-full truncate leading-none">{children}</span>
      {count === undefined || count === 0 ? null : (
        <span className="absolute top-1 right-1.5 text-3xs tabular-nums text-sidebar-muted-foreground/70">
          {count}
        </span>
      )}
    </button>
  );
}
