import { type ComputerUseApp, ComputerUseError, type ThreadId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

import * as ComputerUse from "../../../computer/ComputerUse.ts";
import * as ComputerUseActivity from "../../../computer/ComputerUseActivity.ts";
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

/** The running app an agent's `app` names, found as the worker finds it: by pid, else by name. */
const findApp = Effect.fnUntraced(function* (
  computer: ComputerUse.ComputerUse["Service"],
  target: string,
) {
  const wanted = target.trim();
  if (/^\d+$/.test(wanted)) {
    const { apps } = yield* computer.apps({});
    return apps.find((app) => app.pid === Number(wanted));
  }
  const { apps } = yield* computer.apps({ query: wanted });
  const lower = wanted.toLowerCase();
  return apps.find((app) => app.name.toLowerCase() === lower) ?? apps[0];
});

const handlers = Effect.gen(function* () {
  const computer = yield* ComputerUse.ComputerUse;
  const activity = yield* ComputerUseActivity.ComputerUseActivity;

  /** Runs `use` in the app `target` names, shown in the menu bar as in use. */
  const inApp = Effect.fn("ComputerUse.inApp")(function* <A>(
    threadId: ThreadId,
    target: string,
    use: Effect.Effect<A, ComputerUseError>,
  ) {
    const app: ComputerUseApp | undefined = yield* findApp(computer, target).pipe(
      Effect.orElseSucceed(() => undefined),
    );
    return yield* activity.inUse(threadId, app?.name ?? target.trim(), use);
  });

  return {
    computer_apps: McpToolAccess.readsAsCaller((input) =>
      requireComputerUse.pipe(Effect.andThen(computer.apps(input))),
    ),
    computer_snapshot: McpToolAccess.readsAsCaller((input) =>
      Effect.gen(function* () {
        const { thread } = yield* requireComputerUse;
        return yield* inApp(thread.threadId, input.app, computer.snapshot(input, thread.threadId));
      }),
    ),
    computer_act: McpToolAccess.actsAsCaller((input) =>
      Effect.gen(function* () {
        const { thread } = yield* requireComputerUse;
        return yield* inApp(thread.threadId, input.app, computer.act(input, thread.threadId));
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
