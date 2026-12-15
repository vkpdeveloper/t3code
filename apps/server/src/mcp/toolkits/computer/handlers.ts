import { ComputerUseError, type ThreadId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as ComputerUse from "../../../computer/ComputerUse.ts";
import * as ComputerUseAccess from "../../../computer/ComputerUseAccess.ts";
import * as ComputerUseActivity from "../../../computer/ComputerUseActivity.ts";
import * as McpClientInput from "../../McpClientInput.ts";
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
          "Computer Use is off here. It runs only when T3 Code runs on a Mac; there, ask the user to turn it on in Settings > Browser > Computer Use and finish its setup. It applies when the agent session next starts, such as in a new thread. Do not drive the app another way instead.",
      }),
  ),
);

const handlers = Effect.gen(function* () {
  const computer = yield* ComputerUse.ComputerUse;
  const activity = yield* ComputerUseActivity.ComputerUseActivity;
  const access = yield* ComputerUseAccess.ComputerUseAccess;

  /**
   * Runs `use` in the app `target` names once this thread may use it, shown in the menu bar.
   * `use` gets the app's pid, so the worker acts in the app that was allowed.
   */
  const inApp = Effect.fn("ComputerUse.inApp")(function* <A>(
    threadId: ThreadId,
    target: string,
    use: (app: string) => Effect.Effect<A, ComputerUseError>,
  ) {
    const { apps } = yield* computer.apps({});
    const app = yield* access.admit({ threadId, target, apps, ask: McpClientInput.askApproval });
    return yield* activity.inUse(
      threadId,
      app.name,
      use(app.pid === null ? app.name : String(app.pid)),
    );
  });

  return {
    computer_apps: McpToolAccess.readsAsCaller((input) =>
      requireComputerUse.pipe(
        Effect.andThen(computer.apps(input)),
        Effect.flatMap(({ apps }) => access.markBlocked(apps)),
        Effect.map((apps) => ({ apps })),
      ),
    ),
    computer_snapshot: McpToolAccess.readsAsCaller((input) =>
      Effect.gen(function* () {
        const { thread } = yield* requireComputerUse;
        return yield* inApp(thread.threadId, input.app, (app) =>
          computer.snapshot({ ...input, app }, thread.threadId),
        );
      }),
    ),
    computer_act: McpToolAccess.actsAsCaller((input) =>
      Effect.gen(function* () {
        const { thread } = yield* requireComputerUse;
        return yield* inApp(thread.threadId, input.app, (app) =>
          computer.act({ ...input, app }, thread.threadId),
        );
      }),
    ),
  } satisfies McpToolAccess.Handlers<typeof ComputerToolkit.tools>;
});

export const layerStandard = McpToolAccess.toLayer(
  ComputerStandardToolkit,
  handlers.pipe(Effect.map(({ computer_snapshot: _, ...standard }) => standard)),
);

export const layerSnapshot = McpToolAccess.toLayer(
  ComputerSnapshotToolkit,
  handlers.pipe(Effect.map(({ computer_snapshot }) => ({ computer_snapshot }))),
);
