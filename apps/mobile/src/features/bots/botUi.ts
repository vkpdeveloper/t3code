import { botUiIndexPath } from "@t3tools/client-runtime/bots";
import { deriveWorkspaceMutationId } from "@t3tools/client-runtime/state/threads";
import type { AssetResource } from "@t3tools/contracts";

import { useAssetUrlState } from "../../state/assets";
import type { EnvironmentBot } from "../../state/bots";
import { useQuietThreadVisibleTurnItems } from "../../state/use-thread-detail";

/**
 * The bot's own page, minted like any workspace HTML file: the URL serves `ui/index.html` and
 * the files beside it, nothing else. It is minted again whenever the bot's thread may have
 * changed its files, which also tells whether the page exists. Web reads it the same way.
 */
export function useBotUi(entry: EnvironmentBot) {
  const threadRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const revision = JSON.stringify(
    deriveWorkspaceMutationId(useQuietThreadVisibleTurnItems(threadRef), null),
  );
  const resource: AssetResource = {
    _tag: "workspace-file",
    threadId: entry.bot.threadId,
    path: botUiIndexPath(entry.bot),
  };
  const state = useAssetUrlState(entry.environmentId, resource, revision);
  return { state, available: state._tag === "Success" };
}
