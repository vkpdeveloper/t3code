import { T, useGT } from "gt-react";

import { isElectron } from "../../env";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import { ScheduledTasksContent } from "../settings/ScheduledTasksSettings";
import { SettingsScopeProvider } from "../settings/SettingsScopeContext";
import { SidebarInset } from "../ui/sidebar";
import { WorkspaceBreadcrumb, WorkspaceBreadcrumbItem } from "../WorkspaceBreadcrumb";
import { WorkspacePageContainer } from "../WorkspacePageContainer";
import { WorkspacePageHeader } from "../WorkspacePageHeader";

// Every machine and project: this page has no scope picker, unlike Settings.
const ALL_SCOPE = {};
const ignoreScopeChange = () => {};

export function AutomationsPage() {
  const gt = useGT();
  return (
    <SidebarInset
      {...workspaceAreaProps("automations", 1)}
      className="h-dvh min-h-0 overflow-hidden overscroll-y-none"
    >
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden bg-background">
        <WorkspacePageHeader electron={isElectron} className="border-b border-border">
          <WorkspaceBreadcrumb ariaLabel={gt`Automations breadcrumb`}>
            <WorkspaceBreadcrumbItem current>
              <h1 className="truncate">
                <T context="page title, list of scheduled and webhook tasks">Automations</T>
              </h1>
            </WorkspaceBreadcrumbItem>
          </WorkspaceBreadcrumb>
        </WorkspacePageHeader>

        <div className="topbar-scroll-fade scrollbar-gutter-both min-h-0 flex-1 overflow-y-auto">
          <WorkspacePageContainer className="gap-8">
            <SettingsScopeProvider search={ALL_SCOPE} onChange={ignoreScopeChange}>
              <ScheduledTasksContent />
            </SettingsScopeProvider>
          </WorkspacePageContainer>
        </div>
      </div>
    </SidebarInset>
  );
}
