import type { ReactNode } from "react";
import { NativeStackScreenOptions } from "../../../native/StackHeader";
import { MachinesScreen } from "../../machines/MachinesScreen";
import { UsageRouteScreen } from "../../usage/UsageRouteScreen";
import { WorkflowsScreen } from "../../workflows/WorkflowsScreen";
import type { WorkspacePageTab } from "./workspace-tabs-state";

export function WorkspaceExtraTab(props: {
  readonly tab: WorkspacePageTab;
  readonly headerTrailing?: ReactNode;
}) {
  return (
    <>
      <NativeStackScreenOptions options={{ headerSearchBarOptions: undefined }} />
      {props.tab === "workflows" ? (
        <WorkflowsScreen />
      ) : props.tab === "machines" ? (
        <MachinesScreen headerTrailing={props.headerTrailing} />
      ) : (
        <UsageRouteScreen workspace headerTrailing={props.headerTrailing} />
      )}
    </>
  );
}
