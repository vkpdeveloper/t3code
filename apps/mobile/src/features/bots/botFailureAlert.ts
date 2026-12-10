import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
} from "@t3tools/client-runtime/state/runtime";

import * as Dialog from "../../components/ui/Dialog";
import type { MessageResolver } from "../../i18n/messages";
import { formatEnvironmentQueryError } from "../../state/query";

/**
 * Says why a bot control did nothing. Commands only log their failures, so without this a
 * refused press (a paused bot, a rate limit, a note over the cap) looks like a dead button.
 */
export function alertBotFailure(
  title: string,
  result: AtomCommandResult<unknown, unknown>,
  resolve: MessageResolver,
): void {
  if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return;
  Dialog.alert(title, formatEnvironmentQueryError(result.cause, resolve));
}
