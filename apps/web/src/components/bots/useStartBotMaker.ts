import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { scheduledTaskDefaultModel } from "@t3tools/client-runtime/scheduled-task-model";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { DEFAULT_SERVER_SETTINGS } from "@t3tools/contracts/settings";
import { useNavigate } from "@tanstack/react-router";
import { msg, useMessages } from "gt-react";

import { appAtomRegistry } from "../../rpc/atomRegistry";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { stackedThreadToast, toastManager } from "../ui/toast";

/** "Create with chat": a thread on `environmentId` whose agent asks a few questions and makes the bot. */
export function useStartBotMaker() {
  const navigate = useNavigate();
  const m = useMessages();
  const startMaker = useAtomCommand(serverEnvironment.startBotMaker);
  return async (environmentId: EnvironmentId) => {
    const settings =
      appAtomRegistry.get(serverEnvironment.settingsValueAtom(environmentId)) ??
      DEFAULT_SERVER_SETTINGS;
    const providers =
      appAtomRegistry.get(serverEnvironment.providersValueAtom(environmentId)) ??
      EMPTY_SERVER_PROVIDERS;
    const managedPolicy = appAtomRegistry.get(
      serverEnvironment.configValueAtom(environmentId),
    )?.managedPolicy;
    const modelSelection = scheduledTaskDefaultModel({ settings, providers, managedPolicy }, null);
    if (modelSelection === null) {
      toastManager.add(
        stackedThreadToast({ type: "error", title: m(msg("No model is ready on this machine.")) }),
      );
      return;
    }
    const result = await startMaker({ environmentId, input: { modelSelection } });
    if (result._tag === "Failure") {
      const description = errorDisplayMessage(squashAtomCommandFailure(result), m);
      toastManager.add(
        stackedThreadToast({
          type: "error",
          title: m(msg("Could not start the bot maker.")),
          ...(description === null ? {} : { description }),
        }),
      );
      return;
    }
    void navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams(scopeThreadRef(environmentId, result.value.threadId)),
    });
  };
}
