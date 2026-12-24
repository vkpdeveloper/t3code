import { BrowserUseError } from "@t3tools/contracts/browserUse";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import { PreviewAutomationActInputs } from "@t3tools/contracts/previewAutomation";
import * as Effect from "effect/Effect";
import * as Record from "effect/Record";
import * as Schema from "effect/Schema";

import * as BrowserUse from "../../../browserUse/BrowserUse.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import {
  BrowserUseSnapshotToolkit,
  BrowserUseStandardToolkit,
  BrowserUseToolkit,
} from "./tools.ts";

/** The thread asking, once it may use Browser Use, which never depends on Agent browser access. */
const requireBrowserUse = McpInvocationContext.requireThreadMcpCapability("browser-use").pipe(
  Effect.map(({ thread }) => thread.threadId),
  Effect.mapError(
    () =>
      // oxlint-disable-next-line t3code/require-error-cause -- tool failure is encoded to the agent; this instruction replaces the capability denial
      new BrowserUseError({
        reason: "disabled",
        detail:
          "Browser Use is off. Ask the user to turn it on in Settings > Browser > Browser Use and finish its setup. It applies when the agent session next starts, such as in a new thread. Do not use another browser or tool instead.",
      }),
  ),
);

const decodeActInput = Record.map(PreviewAutomationActInputs, (schema) =>
  Schema.decodeUnknownEffect(schema),
);

const handlers = Effect.gen(function* () {
  const browserUse = yield* BrowserUse.BrowserUse;
  return {
    browser_use_tabs: McpToolAccess.readsAsCaller(() =>
      requireBrowserUse.pipe(Effect.flatMap(browserUse.tabs)),
    ),
    browser_use_open: McpToolAccess.actsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.open(threadId, input))),
    ),
    browser_use_navigate: McpToolAccess.actsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.navigate(threadId, input))),
    ),
    browser_use_snapshot: McpToolAccess.readsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.snapshot(threadId, input))),
    ),
    browser_use_act: McpToolAccess.actsAsCaller(({ action, tabId, ...input }) =>
      Effect.gen(function* () {
        const threadId = yield* requireBrowserUse;
        // The flat schema offers modifiers to every action; decoding would silently drop them.
        if (
          input.modifiers !== undefined &&
          !("modifiers" in PreviewAutomationActInputs[action].fields)
        ) {
          return yield* new OrchestratorMcpFailure({
            code: "invalid_request",
            message: `${action} does not take modifiers; only press does.`,
          });
        }
        const decoded = yield* decodeActInput[action](input).pipe(
          Effect.mapError(
            (cause) =>
              new OrchestratorMcpFailure({ code: "invalid_request", message: cause.message }),
          ),
        );
        return yield* browserUse.act(threadId, tabId, {
          action,
          input: decoded,
        } as BrowserUse.BrowserUseAction);
      }),
    ),
    browser_use_wait_for: McpToolAccess.readsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.waitFor(threadId, input))),
    ),
    browser_use_evaluate: McpToolAccess.actsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.evaluate(threadId, input))),
    ),
    browser_use_close: McpToolAccess.actsAsCaller((input) =>
      requireBrowserUse.pipe(Effect.flatMap((threadId) => browserUse.close(threadId, input))),
    ),
  } satisfies McpToolAccess.Handlers<typeof BrowserUseToolkit.tools>;
});

export const layerStandard = McpToolAccess.toLayer(
  BrowserUseStandardToolkit,
  handlers.pipe(Effect.map(({ browser_use_snapshot: _, ...standard }) => standard)),
);

export const layerSnapshot = McpToolAccess.toLayer(
  BrowserUseSnapshotToolkit,
  handlers.pipe(Effect.map(({ browser_use_snapshot }) => ({ browser_use_snapshot }))),
);
