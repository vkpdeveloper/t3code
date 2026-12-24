import { useAtomValue } from "@effect/atom-react";
import {
  BOT_AMBIENT_MOTION_MS,
  BOT_PET_MOMENT_MS,
  type BotLiveActivity,
  resolveBotPresence,
} from "@t3tools/client-runtime/bots";
import { scopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";
import { useEffect, useState } from "react";

import { useDeadlinePassed } from "../../hooks/useDeadline";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { useNowMinute } from "../../hooks/useNowMinute";
import { appAtomRegistry } from "../../rpc/atomRegistry";
import { useQuietThreadShell } from "../../state/entities";
import type { EnvironmentBot } from "../../state/botEntries";
import {
  botEntryKey,
  botPetMoments,
  botStatuses,
  useBotPetEvents,
  useBotReaction,
  useBotReplying,
  useBotWorkingSinceMs,
} from "../../state/bots";
import { useUiStateStore } from "../../uiStateStore";
import { resolveThreadLastVisitedAt } from "../Sidebar.logic";
import { useBotPet } from "./petRegistry";

/**
 * What a bot's avatar shows, from its thread's shell. `state` is what to draw, `status` what the
 * bot is doing; `reacting` asks the avatar to move; `flourish` is true while a flourish plays, so
 * the desktop pet's walks can skip it; `celebrating` asks for confetti.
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
  const reaction = useBotReaction(entry.environmentId, entry.bot.id);
  const replying = useBotReplying(ref);
  const sessionsNeedYou = useAtomValue(botStatuses.sessionsNeedYouAtom(botEntryKey(entry)));
  const workingSinceMs = useBotWorkingSinceMs(entry);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const momentKey = `${entry.environmentId}:${entry.bot.id}`;
  const events = useBotPetEvents(entry);
  const playing = useAtomValue(botPetMoments.playingAtom(momentKey));
  const momentDone = useDeadlinePassed(
    playing === null ? null : playing.startedAtMs + BOT_PET_MOMENT_MS,
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- records on this device which wins and losses its pet played, so none plays twice
  useEffect(() => {
    if (playing !== null && !momentDone) return;
    botPetMoments.play(appAtomRegistry, momentKey, events, Date.now());
  }, [momentKey, events, playing, momentDone]);
  const lastVisitedAt = resolveThreadLastVisitedAt(shell?.lastVisitedAt, localLastVisitedAt);
  const presence = resolveBotPresence({
    bot: entry.bot,
    shell,
    lastVisitedAt,
    reaction,
    replying,
    live: options.live ?? null,
    greeting: options.hovered,
    nowMs,
    sessionsNeedYou,
    workingSinceMs,
    pet,
    ambient: visible && !options.hovered,
    events,
    moment: playing !== null && !momentDone ? playing.kind : null,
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
    celebrating: presence.celebrating,
    lastVisitedAt,
  };
}

/** True for a moment after a bot's chat opens, when its pet says hello in its mood. */
export function useOpenGreeting(entry: EnvironmentBot): boolean {
  const key = `${entry.environmentId}:${entry.bot.id}`;
  const readOpened = () => ({ key, atMs: Date.now() });
  const [opened, setOpened] = useState(readOpened);
  // Read in the updater: the compiler caches a bare `Date.now()` in render.
  if (opened.key !== key) setOpened(readOpened);
  return !useDeadlinePassed(opened.atMs + BOT_AMBIENT_MOTION_MS);
}
