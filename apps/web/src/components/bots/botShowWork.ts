import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import * as Schema from "effect/Schema";

import { useLocalStorage } from "../../hooks/useLocalStorage";

const ShowWork = Schema.NullOr(Schema.Literal(true));

/**
 * Whether a bot's thread shows its full timeline instead of its chat, remembered per thread on
 * this device. Off by default; the chat is the bot.
 */
export function useBotShowWork(
  bot: { readonly environmentId: EnvironmentId; readonly threadId: ThreadId } | null,
): readonly [boolean, (show: boolean) => void] {
  const [stored, setStored] = useLocalStorage(
    bot === null
      ? "t3code:bot-show-work:none"
      : `t3code:bot-show-work:${bot.environmentId}:${bot.threadId}`,
    null,
    ShowWork,
  );
  return [bot !== null && stored === true, (show) => setStored(show ? true : null)];
}
