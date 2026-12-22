import { useAtomValue } from "@effect/atom-react";
import {
  BOT_AMBIENT_MOTION_MS,
  BOT_PET_MOMENT_MS,
  type BotLiveActivity,
  type BotPetEvent,
  botPetEvents,
  type BotStatusLine,
  botLiveActivity,
  botShellIsReplying,
  botsNeedingMachineLabel,
  botUnreadCount,
  botWorkingSinceMs,
  resolveBotPetSheets,
  resolveBotPresence,
  resolveBotStatusLine,
} from "@t3tools/client-runtime/bots";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId, ScopedThreadRef } from "@t3tools/contracts";
import { Atom } from "effect/reactivity";
import { useEffect, useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import { useAppForeground, useIsFocused } from "../../lib/screenState.ts";
import { environmentBotKey, environmentBots, type EnvironmentBot } from "../../state/bots.ts";
import { savedEnvironmentLabelsAtom } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { connectedEnvironmentIdsAtom, useDeadlinePassed } from "../../state/threadList.ts";
import {
  environmentProjects,
  environmentThreadDetails,
  environmentThreadShells,
} from "../../state/threads.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { botStatusText } from "./botCopy.ts";
import { botPetMoments } from "./petMoments.ts";
import { useBotPetList } from "./petSprites.ts";

export const botEntryKey = (entry: EnvironmentBot) =>
  environmentBotKey(entry.environmentId, entry.bot.id);

export const botThreadRef = (entry: EnvironmentBot): ScopedThreadRef => ({
  environmentId: entry.environmentId,
  threadId: entry.bot.threadId,
});

// Reads the live shell, but changes only when replying starts or stops, so an avatar does not
// re-render on every streamed token.
const botReplyingAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const shell = get(environmentThreadShells.threadShellAtom(parseThreadKey(key)));
    return shell !== null && botShellIsReplying(shell.source);
  }).pipe(Atom.withLabel(`nitro:bot-replying:${key}`)),
);

// When the bot's run or its earliest still-running watched session started; null when none runs.
const botWorkingSinceAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBots.environmentBotsAtom).find(
      (candidate) => botEntryKey(candidate) === key,
    );
    if (entry === undefined) return null;
    const threadIds = [
      entry.bot.threadId,
      ...(entry.bot.sessions ?? []).filter((session) => session.watching).map((s) => s.threadId),
    ];
    return botWorkingSinceMs(
      threadIds.map((threadId) =>
        get(
          environmentThreadShells.quietThreadShellAtom({
            environmentId: entry.environmentId,
            threadId,
          }),
        ),
      ),
    );
  }).pipe(Atom.withLabel(`nitro:bot-working-since:${key}`)),
);

const EMPTY_PET_EVENTS: ReadonlyArray<BotPetEvent> = [];

// What the bot's pet can react to; a new array only when an event changes.
const botPetEventsAtom = Atom.family((key: string) => {
  let previous = EMPTY_PET_EVENTS;
  return Atom.make((get) => {
    const entry = get(environmentBots.environmentBotsAtom).find(
      (candidate) => botEntryKey(candidate) === key,
    );
    if (entry === undefined) return EMPTY_PET_EVENTS;
    const sessionShells = new Map(
      (entry.bot.sessions ?? []).map((session) => [
        session.threadId,
        get(
          environmentThreadShells.quietThreadShellAtom({
            environmentId: session.environmentId ?? entry.environmentId,
            threadId: session.threadId,
          }),
        ),
      ]),
    );
    const shell = get(environmentThreadShells.quietThreadShellAtom(botThreadRef(entry)));
    const next = botPetEvents({ bot: entry.bot, shell, sessionShells });
    if (
      next.length !== previous.length ||
      next.some(
        (event, index) => event.id !== previous[index]?.id || event.atMs !== previous[index]?.atMs,
      )
    ) {
      previous = next.length === 0 ? EMPTY_PET_EVENTS : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`nitro:bot-pet-events:${key}`));
});

/**
 * What a bot's avatar plays, its status line and its new-message count. Reads one bot and its
 * thread's quiet shell, so a change to one bot re-renders only what shows that bot. `reacting`
 * asks the avatar to move for a reaction or this minute's flourish, which plays only in the
 * foreground.
 */
export function useBotPresence(
  entry: EnvironmentBot,
  options?: { readonly greeting?: boolean; readonly live?: BotLiveActivity | null },
) {
  const ref = botThreadRef(entry);
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(ref));
  const nowMs = useNowMinuteMs();
  const reaction = useAtomValue(environmentBots.botReactionAtom(botEntryKey(entry)));
  const replying = useAtomValue(botReplyingAtom(threadKey(ref)));
  const workingSinceMs = useAtomValue(botWorkingSinceAtom(botEntryKey(entry)));
  const sheets = resolveBotPetSheets(useBotPetList(entry.environmentId), entry.bot.pet);
  const foreground = useAppForeground();
  const momentKey = botEntryKey(entry);
  const events = useAtomValue(botPetEventsAtom(momentKey));
  const playing = useAtomValue(botPetMoments.playingAtom(momentKey));
  const momentDone = useDeadlinePassed(
    playing === null ? null : playing.startedAtMs + BOT_PET_MOMENT_MS,
  );
  // Records on this phone which wins and losses its pet played, so none plays twice.
  useEffect(() => {
    // Away from the app nobody sees it; it plays when the user comes back, if still fresh.
    if (!foreground || (playing !== null && !momentDone)) return;
    botPetMoments.play(appAtomRegistry, momentKey, events, Date.now());
  }, [momentKey, events, playing, momentDone, foreground]);
  const presence = resolveBotPresence({
    bot: entry.bot,
    shell,
    lastVisitedAt: shell?.lastVisitedAt,
    reaction,
    replying,
    live: options?.live ?? null,
    greeting: options?.greeting === true,
    nowMs,
    workingSinceMs,
    pet: {
      learned: sheets.learned,
      moods: sheets.kind === "custom" ? sheets.pet.moods : sheets.overlay?.moods,
    },
    ambient: foreground,
    events,
    moment: playing !== null && !momentDone ? playing.kind : null,
  });
  // A flourish plays at the start of its minute; one shared deadline per minute ends it.
  const flourishDone = useDeadlinePassed(
    presence.flourish === null ? null : nowMs + BOT_AMBIENT_MOTION_MS,
  );
  const flourish = presence.flourish !== null && !flourishDone ? presence.flourish : null;
  const statusLine = resolveBotStatusLine({
    bot: entry.bot,
    state: presence.state,
    unreadCount: presence.unreadCount,
    nowMs,
  });
  return {
    state: flourish ?? presence.state,
    reacting: presence.reacting || flourish !== null,
    unreadCount: presence.unreadCount,
    statusLine,
    celebrating: presence.celebrating,
  };
}

/** Pets move only while their screen is the one in front and the app is open. */
export function useBotScreenActive(): boolean {
  const focused = useIsFocused();
  const foreground = useAppForeground();
  return focused && foreground;
}

/** True for a moment after a bot's chat opens, when its pet says hello in its mood. */
export function useOpenGreeting(entry: EnvironmentBot): boolean {
  const key = botEntryKey(entry);
  const readOpened = () => ({ key, atMs: Date.now() });
  const [opened, setOpened] = useState(readOpened);
  // Read in the updater: the compiler caches a bare `Date.now()` in render.
  if (opened.key !== key) setOpened(readOpened);
  return !useDeadlinePassed(opened.atMs + BOT_AMBIENT_MOTION_MS);
}

/** What the bot's running turn is doing, for its own screen, where the thread is loaded. */
export function useBotLiveActivity(entry: EnvironmentBot): BotLiveActivity | null {
  const ref = botThreadRef(entry);
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(ref));
  const items = useAtomValue(environmentThreadDetails.quietVisibleTurnItemsAtom(ref));
  return botLiveActivity(items, shell?.runtime?.activeRunId ?? null);
}

/** New bot messages across every bot, for the collapsed Bots header. */
export const botsUnreadTotalAtom = Atom.make((get) => {
  let total = 0;
  for (const entry of get(environmentBots.environmentBotsAtom)) {
    const shell = get(environmentThreadShells.quietThreadShellAtom(botThreadRef(entry)));
    if (shell === null) continue;
    total += botUnreadCount({
      recentRuns: entry.bot.recentRuns,
      lastVisitedAt: shell.lastVisitedAt,
      latestRun: shell.latestRun,
    });
  }
  return total;
}).pipe(Atom.withLabel("nitro:bots-unread-total"));

const EMPTY_KEYS: ReadonlySet<string> = new Set();
let previousLabelKeys = EMPTY_KEYS;
/** Bots whose name a bot on another machine shares, which show their machine's name. */
export const botMachineLabelKeysAtom = Atom.make((get) => {
  const next = botsNeedingMachineLabel(get(environmentBots.environmentBotsAtom), botEntryKey);
  if (next.size === previousLabelKeys.size && [...next].every((key) => previousLabelKeys.has(key)))
    return previousLabelKeys;
  previousLabelKeys = next.size === 0 ? EMPTY_KEYS : next;
  return previousLabelKeys;
}).pipe(Atom.withLabel("nitro:bot-machine-label-keys"));

export interface BotEnvironment {
  readonly environmentId: EnvironmentId;
  readonly label: string;
}

let previousEnvironments: ReadonlyArray<BotEnvironment> = [];
/** Connected environments whose Labs → Bots is on, where a bot can be made. */
export const botEnvironmentsAtom = Atom.make((get) => {
  const labels = get(savedEnvironmentLabelsAtom);
  // Every connected environment is saved, so it always has the machine name it was saved under.
  const next = get(connectedEnvironmentIdsAtom).flatMap((environmentId) => {
    const label =
      get(serverEnvironment.configValueAtom(environmentId))?.environment.label ??
      labels.get(environmentId);
    return label !== undefined && get(serverEnvironment.botsEnabledAtom(environmentId))
      ? [{ environmentId, label }]
      : [];
  });
  if (
    next.length === previousEnvironments.length &&
    next.every(
      (environment, index) =>
        environment.environmentId === previousEnvironments[index]?.environmentId &&
        environment.label === previousEnvironments[index]?.label,
    )
  ) {
    return previousEnvironments;
  }
  previousEnvironments = next;
  return next;
}).pipe(Atom.withLabel("nitro:bot-environments"));

export function useBotEnvironments(): ReadonlyArray<BotEnvironment> {
  return useAtomValue(botEnvironmentsAtom);
}

/** The machine's name, for a bot whose name another machine's bot shares; null otherwise. */
export function useBotMachineLabel(entry: EnvironmentBot): string | null {
  const keys = useAtomValue(botMachineLabelKeysAtom);
  const labels = useAtomValue(savedEnvironmentLabelsAtom);
  const config = useAtomValue(serverEnvironment.configValueAtom(entry.environmentId));
  if (!keys.has(botEntryKey(entry))) return null;
  return config?.environment.label ?? labels.get(entry.environmentId) ?? null;
}

/** The bot's status line in words, naming the project of a session it just started. */
export function useBotStatusText(entry: EnvironmentBot, line: BotStatusLine): string {
  const resolve = useMessages();
  const projects = useAtomValue(environmentProjects.projectsAtom);
  return botStatusText(
    line,
    resolve,
    (projectId) =>
      projects.find(
        (project) => project.environmentId === entry.environmentId && project.id === projectId,
      )?.title ?? null,
  );
}

/** A bot just made on this phone, whose pet says hello when its chat first opens. */
export const justCreatedBotKeyAtom = Atom.make<string | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:just-created-bot"),
);
