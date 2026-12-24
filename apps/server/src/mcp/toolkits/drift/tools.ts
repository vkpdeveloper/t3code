import { DriftError, DriftScreenPoint, DriftScreenPosition } from "@t3tools/contracts/drift";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import { McpCapabilityUnavailableError } from "@t3tools/contracts/previewAutomation";
import * as McpSchema from "effect/ai/McpSchema";
import * as Tool from "effect/ai/Tool";
import * as Toolkit from "effect/ai/Toolkit";
import * as Schema from "effect/Schema";

import * as DriftService from "../../../drift/DriftService.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";

const DRIFT_SHOW_TEXT_MAX_LENGTH = 400;

const DriftShowTool = Tool.make("drift_show", {
  description:
    'Show text on the user\'s screen, above every app, or point at a spot on it. Use it whenever they ask you to say, show, write or display something, and to point out what they ask about, but not to report what you did. Text starts small, goes where it covers the least, and shows for `seconds` (default 6); a new show replaces the last. To resize what is shown now, or was last, call it with only `scale`: "20% larger" is 1.2, "bigger" about 1.3, "smaller" about 0.75. `fill` makes it as large as fits the screen\'s width, for "biggest possible".',
  parameters: Schema.Struct({
    text: Schema.optionalKey(
      Schema.String.check(Schema.isMaxLength(DRIFT_SHOW_TEXT_MAX_LENGTH)).annotate({
        description: "What to show. Leave it out to resize what was shown. Line breaks are kept.",
      }),
    ),
    scale: Schema.optionalKey(
      Schema.Finite.check(Schema.isBetween({ minimum: 0.25, maximum: 20 })).annotate({
        description: "Multiplies the size of the text on screen now, or shown last.",
      }),
    ),
    fill: Schema.optionalKey(Schema.Boolean),
    position: Schema.optionalKey(
      DriftScreenPosition.annotate({
        description: 'Only where the user asks for one. Default "auto".',
      }),
    ),
    point: Schema.optionalKey(
      DriftScreenPoint.annotate({
        description:
          "Circle this spot, with `text` beside it: screen points from the main display's top-left, as `list_windows` and `get_desktop_state` report them.",
      }),
    ),
    seconds: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 600 }))),
    clear: Schema.optionalKey(
      Schema.Boolean.annotate({ description: "Take down what is shown instead." }),
    ),
  }),
  success: Schema.Struct({ shown: Schema.Boolean }),
  failure: Schema.Union([DriftError, OrchestratorMcpFailure, McpCapabilityUnavailableError]),
  dependencies: [McpInvocationContext.McpInvocationContext, DriftService.DriftService],
})
  .annotate(Tool.Title, "Show on screen")
  .annotate(Tool.Readonly, false)
  .annotate(Tool.Destructive, false)
  .annotate(Tool.Idempotent, true)
  .annotate(Tool.OpenWorld, false)
  .annotate(McpSchema.EnabledWhen, McpInvocationContext.hiddenFromOutsideClients);

/** Drift's own tools, which only its agent session lists (`McpHttpServer`'s Drift visibility). */
export const DriftToolkit = Toolkit.make(DriftShowTool);

export const DRIFT_TOOL_NAMES: ReadonlySet<string> = new Set(Object.keys(DriftToolkit.tools));
