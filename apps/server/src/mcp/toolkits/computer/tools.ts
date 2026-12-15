import {
  ComputerUseActInput,
  ComputerUseActResult,
  ComputerUseAppsInput,
  ComputerUseAppsResult,
  ComputerUseError,
  ComputerUseSnapshotInput,
  ComputerUseSnapshotResult,
  OrchestratorMcpFailure,
} from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { McpSchema, Tool, Toolkit } from "effect/ai";

import * as ComputerUse from "../../../computer/ComputerUse.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";

const dependencies = [
  McpInvocationContext.McpInvocationContext,
  ThreadManagementService.ThreadManagementService,
  ComputerUse.ComputerUse,
];

const ComputerToolFailure = Schema.Union([ComputerUseError, OrchestratorMcpFailure]);

const ComputerAppsTool = Tool.make("computer_apps", {
  description:
    "Computer Use: list desktop apps running on the machine that runs T3 Code, foreground first. Use it when the user asks for Computer Use or the task needs a desktop app. Websites go through Browser Use instead: `preview_open` with profileId 'browser-use'.",
  parameters: ComputerUseAppsInput,
  success: ComputerUseAppsResult,
  failure: ComputerToolFailure,
  dependencies,
})
  .annotate(Tool.Title, "List desktop apps")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Idempotent, true)
  .annotate(Tool.OpenWorld, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenFromOutsideClients);

export const ComputerSnapshotTool = Tool.make("computer_snapshot", {
  description:
    "Computer Use: see an app window as an element tree with refs and, by default, a screenshot. Refs and screenshot coordinates hold until the next snapshot of that app. Snapshot again after acting to check what changed.",
  parameters: ComputerUseSnapshotInput,
  success: ComputerUseSnapshotResult,
  failure: ComputerToolFailure,
  dependencies,
})
  .annotate(Tool.Title, "See desktop app")
  .annotate(Tool.Readonly, true)
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Idempotent, true)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenFromOutsideClients);

const ComputerActTool = Tool.make("computer_act", {
  description:
    "Computer Use: act in an app window. Prefer `ref`. In the background, without moving the user's mouse or taking focus: click on a clickable ref, set_value, perform, scroll without x/y, and on macOS type and press. x/y (screenshot pixels), other clicks, drag and hover use the real mouse and keyboard and bring the window to the front, and refuse while the user is using the Mac or another thread just did. type: text into ref or at the app's caret. set_value: replace a field's whole value. press: `key` with `modifiers`, in ref if given. scroll: deltaX/deltaY lines at ref, x/y or the window; a ref alone scrolls it into view. drag: from ref or x/y to toRef or toX/toY. perform: an action the ref lists. activate: bring the window to the front. Start a closed app from the shell, such as `open -a Name` on macOS.",
  parameters: ComputerUseActInput,
  success: ComputerUseActResult,
  failure: ComputerToolFailure,
  dependencies,
})
  .annotate(Tool.Title, "Act in desktop app")
  .annotate(Tool.Readonly, false)
  .annotate(Tool.Destructive, true)
  .annotate(Tool.Idempotent, false)
  .annotate(Tool.OpenWorld, true)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenFromOutsideClients);

export const ComputerStandardToolkit = Toolkit.make(ComputerAppsTool, ComputerActTool);

export const ComputerSnapshotToolkit = Toolkit.make(ComputerSnapshotTool);

export const ComputerToolkit = Toolkit.make(
  ComputerAppsTool,
  ComputerSnapshotTool,
  ComputerActTool,
);
