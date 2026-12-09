import {
  type BotLiveActivity,
  botUnreadCount,
  resolveBotPetState,
} from "@t3tools/client-runtime/bots";
import { scopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";
import { resolveThreadListRowStatus } from "@t3tools/client-runtime/state/thread-status";

import { useNowMinute } from "../../hooks/useNowMinute";
import { useQuietThreadShell } from "../../state/entities";
import {
  type EnvironmentBot,
  useBotReaction,
  useBotReplying,
  useBotSessionsNeedYou,
} from "../../state/bots";
import { useUiStateStore } from "../../uiStateStore";
import { resolveThreadLastVisitedAt } from "../Sidebar.logic";
import { useBotPet } from "./petRegistry";

/**
 * What a bot's avatar shows and its new-message count, from its thread's shell. A `bot_react`
 * reaction plays over the status-driven state until the server clears it.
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
  const now = useNowMinute();
  const reaction = useBotReaction(entry);
  const replying = useBotReplying(ref);
  const sessionsNeedYou = useBotSessionsNeedYou(entry);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const lastVisitedAt = resolveThreadLastVisitedAt(shell?.lastVisitedAt, localLastVisitedAt);
  // Without its shell there is no visit to count from; show nothing rather than every reply.
  const unreadCount =
    shell === null
      ? 0
      : botUnreadCount({
          recentRuns: entry.bot.recentRuns,
          lastVisitedAt,
          latestRun: shell.latestRun,
        });
  const lastActiveAt = shell?.latestRun?.completedAt ?? shell?.updatedAt ?? entry.bot.updatedAt;
  const status = resolveBotPetState({
    // A session it started waiting on the user needs them as much as its own thread would.
    status: sessionsNeedYou
      ? "approval"
      : shell === null
        ? "ready"
        : resolveThreadListRowStatus({ ...shell, lastVisitedAt }),
    paused: entry.bot.paused,
    unreadCount,
    hovered: options.hovered,
    live: options.live ?? (replying ? "reply" : null),
    lastActiveAtMs: Date.parse(lastActiveAt),
    nowMs: Date.parse(`${now}Z`),
  });
  return {
    ref,
    pet,
    status,
    state: reaction ?? status,
    reacting: reaction !== null,
    unreadCount,
  };
}
