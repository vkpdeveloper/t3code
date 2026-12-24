import {
  BrowserUseActResult,
  BrowserUseCloseInput,
  BrowserUseCloseResult,
  BrowserUseError,
  BrowserUseEvaluateResult,
  BrowserUseNavigateInput,
  BrowserUseOpenInput,
  BrowserUseSnapshotInput,
  BrowserUseSnapshotResult,
  BrowserUseTab,
  BrowserUseTabsResult,
} from "@t3tools/contracts/browserUse";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import {
  PreviewAutomationActInput,
  PreviewAutomationEvaluateInput,
  PreviewAutomationWaitForInput,
} from "@t3tools/contracts/previewAutomation";
import * as McpSchema from "effect/ai/McpSchema";
import * as Tool from "effect/ai/Tool";
import * as Toolkit from "effect/ai/Toolkit";
import * as Schema from "effect/Schema";

import * as BrowserUse from "../../../browserUse/BrowserUse.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as ThreadManagementService from "../../../orchestration-v2/ThreadManagementService.ts";

const dependencies = [
  McpInvocationContext.McpInvocationContext,
  ThreadManagementService.ThreadManagementService,
  BrowserUse.BrowserUse,
];

const BrowserUseToolFailure = Schema.Union([BrowserUseError, OrchestratorMcpFailure]);

const browserUseTool = <T extends Tool.Any>(
  tool: T,
  title: string,
  hints: { readonly readonly: boolean; readonly destructive: boolean },
): T =>
  tool
    .annotate(Tool.Title, title)
    .annotate(Tool.Readonly, hints.readonly)
    .annotate(Tool.Destructive, hints.destructive)
    .annotate(Tool.Idempotent, hints.readonly)
    .annotate(Tool.OpenWorld, true)
    .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenFromOutsideClients) as T;

const BrowserUseTabsTool = browserUseTool(
  Tool.make("browser_use_tabs", {
    description:
      "Browser Use: list your tabs in this thread and the user's own open tabs (read only).",
    // No `parameters`: an empty Schema.Struct serializes to an input schema clients reject.
    success: BrowserUseTabsResult,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "List Browser Use tabs",
  { readonly: true, destructive: false },
);

const BrowserUseOpenTool = browserUseTool(
  Tool.make("browser_use_open", {
    description:
      "Browser Use: open a URL in a background tab of the user's own running browser, signed in as them. Use it for anything that needs the user's accounts, such as sending an email or posting, even when they name no site or tool. Your tabs open in the background in this thread's own tab group and never touch the user's tabs.",
    parameters: BrowserUseOpenInput,
    success: BrowserUseTab,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Open tab in your browser",
  { readonly: false, destructive: false },
);

const BrowserUseNavigateTool = browserUseTool(
  Tool.make("browser_use_navigate", {
    description: "Browser Use: load a URL in one of your Browser Use tabs.",
    parameters: BrowserUseNavigateInput,
    success: BrowserUseTab,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Navigate Browser Use tab",
  { readonly: false, destructive: false },
);

export const BrowserUseSnapshotTool = browserUseTool(
  Tool.make("browser_use_snapshot", {
    description:
      "Browser Use: read a tab as an accessibility tree with refs. Target an element in browser_use_act or browser_use_wait_for with `locator='aria-ref=<ref>'`. Refs die on navigation or the next snapshot. Text caps near 20 KB; browser_use_evaluate reads more.",
    parameters: BrowserUseSnapshotInput,
    success: BrowserUseSnapshotResult,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Read Browser Use tab",
  { readonly: true, destructive: false },
);

const BrowserUseActTool = browserUseTool(
  Tool.make("browser_use_act", {
    description:
      "Browser Use: act in one of your tabs. Target with `locator='aria-ref=<ref>'` from browser_use_snapshot; `x` and `y` go together. click: `button`, `clickCount` 1 to 3. type: literal `text`, `clear=true` replaces it. hover. select: `values` in a native <select>. drag: `source` onto `target`. upload: absolute `paths` into the <input type=file> at `locator`. press: one `key`, such as 'Enter', with `modifiers`. scroll: positive `deltaY` scrolls down. `opened` lists tabs the page opened.",
    parameters: PreviewAutomationActInput,
    success: BrowserUseActResult,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Act in Browser Use tab",
  { readonly: false, destructive: true },
);

const BrowserUseWaitForTool = browserUseTool(
  Tool.make("browser_use_wait_for", {
    description:
      "Browser Use: wait until all given locator, selector, text and URL conditions hold in one of your tabs.",
    parameters: PreviewAutomationWaitForInput,
    success: BrowserUseTab,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Wait in Browser Use tab",
  { readonly: true, destructive: false },
);

const BrowserUseEvaluateTool = browserUseTool(
  Tool.make("browser_use_evaluate", {
    description:
      "Browser Use: run JavaScript in one of your tabs. It can change page state. Returns `{value}`, up to 64 KB.",
    parameters: PreviewAutomationEvaluateInput,
    success: BrowserUseEvaluateResult,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Evaluate in Browser Use tab",
  { readonly: false, destructive: true },
);

const BrowserUseCloseTool = browserUseTool(
  Tool.make("browser_use_close", {
    description:
      "Browser Use: close one of your tabs. Close the tabs you opened before you reply, unless the user asked to keep them.",
    parameters: BrowserUseCloseInput,
    success: BrowserUseCloseResult,
    failure: BrowserUseToolFailure,
    dependencies,
  }),
  "Close Browser Use tab",
  { readonly: false, destructive: false },
);

export const BrowserUseStandardToolkit = Toolkit.make(
  BrowserUseTabsTool,
  BrowserUseOpenTool,
  BrowserUseNavigateTool,
  BrowserUseActTool,
  BrowserUseWaitForTool,
  BrowserUseEvaluateTool,
  BrowserUseCloseTool,
);

export const BrowserUseSnapshotToolkit = Toolkit.make(BrowserUseSnapshotTool);

export const BrowserUseToolkit = Toolkit.make(
  BrowserUseTabsTool,
  BrowserUseOpenTool,
  BrowserUseNavigateTool,
  BrowserUseSnapshotTool,
  BrowserUseActTool,
  BrowserUseWaitForTool,
  BrowserUseEvaluateTool,
  BrowserUseCloseTool,
);
