import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId, NodeId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT, useMessages } from "gt-react";
import { useState } from "react";

import { serverEnvironment } from "../../state/server";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { toastBotFailure } from "./botFailureToast";

/** Stops a bot's run, or a session or helper it started. */
export function useStopTurn(environmentId: EnvironmentId) {
  const gt = useGT();
  const m = useMessages();
  const interruptTurn = useAtomCommand(threadEnvironment.interruptTurn);
  // Stopping needs the operate access the bot's own controls need.
  const canStop = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(environmentId));
  const [stopping, setStopping] = useState(false);
  const stop = async (input: { readonly threadId: ThreadId; readonly subagentId?: NodeId }) => {
    setStopping(true);
    const result = await interruptTurn({ environmentId, input });
    setStopping(false);
    toastBotFailure(gt`Could not stop it`, result, m);
  };
  return { stop, disabled: stopping || !canStop };
}
