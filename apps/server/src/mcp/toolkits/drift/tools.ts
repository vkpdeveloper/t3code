import {
  DriftError,
  DriftScreenPoint,
  DriftScreenPosition,
  DriftScreenSize,
  McpCapabilityUnavailableError,
  OrchestratorMcpFailure,
} from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { McpSchema, Tool, Toolkit } from "effect/ai";

import * as DriftService from "../../../drift/DriftService.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";

export const DRIFT_SHOW_TEXT_MAX_LENGTH = 400;

const DriftShowTool = Tool.make("drift_show", {
  description:
    "Show text on the user's screen, above every app, or point at a spot on it. Use it whenever they ask you to say, show, write or display something, and to point out what they ask about, but not to report what you did. It shows for `seconds` (default 6), and a new show replaces the last.",
  parameters: Schema.Struct({
    text: Schema.optionalKey(
      Schema.String.check(Schema.isMaxLength(DRIFT_SHOW_TEXT_MAX_LENGTH)).annotate({
        description: "What to show. Line breaks are kept.",
      }),
    ),
    size: Schema.optionalKey(
      DriftScreenSize.annotate({
        description: '"max" fills the screen with the text. Default "large".',
      }),
    ),
    position: Schema.optionalKey(
      DriftScreenPosition.annotate({ description: 'Default "center".' }),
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
