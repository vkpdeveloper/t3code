import { ComputerUseError } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as ComputerUse from "../../../computer/ComputerUse.ts";
import * as McpInvocationContext from "../../McpInvocationContext.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import { ComputerSnapshotToolkit, ComputerStandardToolkit, ComputerToolkit } from "./tools.ts";

const requireComputerUse = McpInvocationContext.requireThreadMcpCapability("computer").pipe(
  Effect.mapError(
    () =>
      // oxlint-disable-next-line t3code/require-error-cause -- tool failure is encoded to the agent; this instruction replaces the capability denial
      new ComputerUseError({
        reason: "disabled",
        detail:
          "Computer Use is off here. It runs only when T3 Code runs on a Mac; there, ask the user to turn it on in Settings > Browser > Computer Use and finish its setup. It applies when the agent session next starts, such as in a new thread.",
      }),
  ),
);

const handlers = {
  computer_apps: McpToolAccess.readsAsCaller((input) =>
    requireComputerUse.pipe(
      Effect.andThen(ComputerUse.ComputerUse),
      Effect.flatMap((computer) => computer.apps(input)),
    ),
  ),
  computer_snapshot: McpToolAccess.readsAsCaller((input) =>
    requireComputerUse.pipe(
      Effect.andThen(ComputerUse.ComputerUse),
      Effect.flatMap((computer) => computer.snapshot(input)),
    ),
  ),
  computer_act: McpToolAccess.actsAsCaller((input) =>
    requireComputerUse.pipe(
      Effect.andThen(ComputerUse.ComputerUse),
      Effect.flatMap((computer) => computer.act(input)),
    ),
  ),
} satisfies McpToolAccess.Handlers<typeof ComputerToolkit.tools>;

const { computer_snapshot, ...standardHandlers } = handlers;

export const layerStandard = McpToolAccess.toLayer(ComputerStandardToolkit, standardHandlers);

export const layerSnapshot = McpToolAccess.toLayer(ComputerSnapshotToolkit, { computer_snapshot });
