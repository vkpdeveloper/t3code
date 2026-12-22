import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
} from "@t3tools/client-runtime/state/runtime";

import type { MessageResolver } from "../../i18n/messages.ts";
import { environmentQueryError } from "../../state/query.ts";
import { alert } from "../../ui/uikit.ts";

/**
 * Says why a bot control did nothing. Commands only log their failures, so without this a
 * refused press (a paused bot, a rate limit, a note over the cap) looks like a dead button.
 */
export function alertBotFailure(
  title: string,
  result: AtomCommandResult<unknown, unknown>,
  m: MessageResolver,
): void {
  if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return;
  alert(title, environmentQueryError(result.cause, m));
}
