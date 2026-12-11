import {
  BOT_AMBIENT_MOTION_MS,
  type BotLiveActivity,
  resolveBotPresence,
} from "@t3tools/client-runtime/bots";
import { scopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";

import { useDeadlinePassed } from "../../hooks/useDeadline";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { useNowMinute } from "../../hooks/useNowMinute";
import { useQuietThreadShell } from "../../state/entities";
import {
  type EnvironmentBot,
  useBotReaction,
  useBotReplying,
  useBotSessionsNeedYou,
  useBotWorkingSinceMs,
} from "../../state/bots";
import { useUiStateStore } from "../../uiStateStore";
import { resolveThreadLastVisitedAt } from "../Sidebar.logic";
import { useBotPet } from "./petRegistry";

/**
 * What a bot's avatar shows and its new-message count, from its thread's shell. `state` is what
 * to draw, `status` what the bot is doing; `reacting` asks the avatar to move for a reaction, a
 * tired check-in or this minute's flourish. `flourish` is true while a flourish plays, so a
 * surface with motions of its own (the desktop pet's walks) can skip it.
 */
export function useBotPresence(
  entry: EnvironmentBot,
  options: { readonly hovered: boolean; readonly live?: BotLiveActivity | null },
) {
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const shell = useQuietThreadShell(ref);
  const localLastVisitedAt = useUiStateStore(
    (state) => state.threadLastVisitedAtById[scopedThreadKey(ref)],
  );
  const nowMs = Date.parse(`${useNowMinute()}Z`);
  const visible = useDocumentVisible();
  const reaction = useBotReaction(entry);
  const replying = useBotReplying(ref);
  const sessionsNeedYou = useBotSessionsNeedYou(entry);
  const workingSinceMs = useBotWorkingSinceMs(entry);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const presence = resolveBotPresence({
    bot: entry.bot,
    shell,
    lastVisitedAt: resolveThreadLastVisitedAt(shell?.lastVisitedAt, localLastVisitedAt),
    reaction,
    replying,
    live: options.live ?? null,
    greeting: options.hovered,
    nowMs,
    sessionsNeedYou,
    workingSinceMs,
    pet,
    ambient: visible && !options.hovered,
  });
  // A flourish plays at the start of its minute; one shared deadline per minute ends it.
  const flourishDone = useDeadlinePassed(
    presence.flourish === null ? null : nowMs + BOT_AMBIENT_MOTION_MS,
  );
  const flourish = presence.flourish !== null && !flourishDone ? presence.flourish : null;
  return {
    ref,
    pet,
    status: presence.status,
    state: flourish ?? presence.state,
    reacting: presence.reacting || flourish !== null,
    flourish: flourish !== null,
    unreadCount: presence.unreadCount,
  };
}
