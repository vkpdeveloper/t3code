import type { ScopedThreadRef } from "@t3tools/contracts";
import { View } from "nitro-ui-renderer";

import { useBotSessionOwner, useBotWatcher } from "../../state/bots.ts";
import { BotGuestAvatar } from "./BotGuestAvatar.tsx";

/** The still pet of the bot watching or that started this thread, before a row's title. */
export function BotStartedByMark(props: {
  readonly threadRef: ScopedThreadRef;
  readonly size: number;
}) {
  const watcher = useBotWatcher(props.threadRef);
  const owner = useBotSessionOwner(props.threadRef);
  const bot = watcher ?? owner;
  if (bot === null) return null;
  return (
    <View layout={{ marginRight: 4, flexShrink: 0 }}>
      <BotGuestAvatar environmentId={bot.environmentId} pet={bot.bot.pet} size={props.size} />
    </View>
  );
}
