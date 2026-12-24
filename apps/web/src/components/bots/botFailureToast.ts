import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
} from "@t3tools/client-runtime/state/runtime";

import type { MessageResolver } from "~/i18n/messages";

import { formatEnvironmentQueryError } from "../../state/query";
import { stackedThreadToast, toastManager } from "../ui/toast";

/**
 * Says why a bot control did nothing. Commands only log their failures, so without this a
 * refused press (a paused bot, a rate limit, a note over the cap) looks like a dead button.
 */
export function toastBotFailure(
  title: string,
  result: AtomCommandResult<unknown, unknown>,
  resolve: MessageResolver,
): void {
  if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return;
  toastManager.add(
    stackedThreadToast({
      type: "error",
      title,
      description: formatEnvironmentQueryError(result.cause, resolve),
    }),
  );
}

/** Says what was done, with a way back. */
export function toastBotUndo(title: string, undoLabel: string, onUndo: () => void): void {
  const id = toastManager.add(
    stackedThreadToast({
      type: "success",
      title,
      actionProps: {
        children: undoLabel,
        onClick: () => {
          toastManager.close(id);
          onUndo();
        },
      },
    }),
  );
}
