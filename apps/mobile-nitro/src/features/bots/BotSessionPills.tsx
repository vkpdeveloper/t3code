import type { BotChatSessionStart } from "@t3tools/client-runtime/bots";
import type { BotId, EnvironmentId, ScopedThreadRef } from "@t3tools/contracts";

const NO_STARTS: ReadonlyArray<BotChatSessionStart> = [];

/** The sessions a bot started or watches, for placing them under its replies; none for no bot. */
export function useBotSessionStarts(
  _environmentId: EnvironmentId | null,
  _botId: BotId | null,
): ReadonlyArray<BotChatSessionStart> {
  return NO_STARTS;
}

export function BotSessionPills(_props: {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly refs: ReadonlyArray<ScopedThreadRef>;
  readonly onShowAll: () => void;
}) {
  return null;
}
