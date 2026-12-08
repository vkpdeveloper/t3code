import { useLocation, useNavigate } from "@tanstack/react-router";
import { T } from "gt-react";
import { CalendarClockIcon, MonitorIcon } from "lucide-react";
import type { ReactNode } from "react";

import { SidebarMenu, SidebarMenuButton, SidebarMenuItem, useSidebarMobile } from "../ui/sidebar";

export function SidebarPageLinks() {
  return (
    <SidebarMenu>
      <PageLink to="/automations" icon={<CalendarClockIcon />}>
        <T context="sidebar link to scheduled and webhook tasks">Automations</T>
      </PageLink>
      <PageLink to="/machines" icon={<MonitorIcon />}>
        <T context="sidebar link to the list of connected computers">Machines</T>
      </PageLink>
    </SidebarMenu>
  );
}

function PageLink({
  to,
  icon,
  children,
}: {
  readonly to: "/automations" | "/machines";
  readonly icon: ReactNode;
  readonly children: ReactNode;
}) {
  const navigate = useNavigate();
  const { isMobile, setOpenMobile } = useSidebarMobile();
  const active = useLocation({ select: (location) => location.pathname === to });
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        isActive={active}
        onClick={() => {
          if (isMobile) setOpenMobile(false);
          void navigate({ to });
        }}
      >
        {icon}
        <span>{children}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}
