import { useAtomValue } from "@effect/atom-react";
import {
  BOT_AMBIENT_MOTION_MS,
  BOT_PET_MOMENT_MS,
  type BotPetEvent,
  botPetEvents,
  type BotStatusLine,
  botShellIsReplying,
  botsNeedingMachineLabel,
  resolveBotPetSheets,
  resolveBotPresence,
  resolveBotStatusLine,
} from "@t3tools/client-runtime/bots";
import { botWorkingMinutes } from "@t3tools/client-runtime/bot-status";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { useEffect, useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import { useAppForeground, useIsFocused } from "../../lib/screenState.ts";
import { environmentBotKey, environmentBots, type EnvironmentBot } from "../../state/bots.ts";
import { botStatuses } from "../../state/botStatus.ts";
import { savedEnvironmentLabelsAtom } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { connectedEnvironmentIdsAtom, useDeadlinePassed } from "../../state/threadList.ts";
import { environmentProjects, environmentThreadShells } from "../../state/threads.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { botStatusText } from "./botCopy.ts";
import { useBotStep, useBotStepLabel } from "./botStep.ts";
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
export function useBotPresence(entry: EnvironmentBot, options?: { readonly greeting?: boolean }) {
  const ref = botThreadRef(entry);
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(ref));
  const nowMs = useNowMinuteMs();
  const reaction = useAtomValue(environmentBots.botReactionAtom(botEntryKey(entry)));
  const replying = useAtomValue(botReplyingAtom(threadKey(ref)));
  const key = botEntryKey(entry);
  const workingSinceMs = useAtomValue(botStatuses.workingSinceAtom(key));
  const sessionsNeedYou = useAtomValue(botStatuses.sessionsNeedYouAtom(key));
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
    greeting: options?.greeting === true,
    sessionsNeedYou,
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

export function useMachineLabel(environmentId: EnvironmentId): string | null {
  const saved = useAtomValue(savedEnvironmentLabelsAtom, (labels) => labels.get(environmentId));
  const label = useAtomValue(
    serverEnvironment.configValueAtom(environmentId),
    (config) => config?.environment.label,
  );
  return label ?? saved ?? null;
}

/** The machine's name, for a bot whose name another machine's bot shares; null otherwise. */
export function useBotMachineLabel(entry: EnvironmentBot): string | null {
  const keys = useAtomValue(botMachineLabelKeysAtom);
  const label = useMachineLabel(entry.environmentId);
  return keys.has(botEntryKey(entry)) ? label : null;
}

/**
 * How the bot is doing, in one line. `threadLoaded` adds what it does now and for how long, on a
 * page that has its thread open.
 */
export function useBotStatusText(
  entry: EnvironmentBot,
  line: BotStatusLine,
  threadLoaded = false,
): string {
  const m = useMessages();
  const status = useAtomValue(botStatuses.statusAtom(botEntryKey(entry)));
  const machine = useMachineLabel(entry.environmentId);
  const threadRef = botThreadRef(entry);
  const activeRunId = useAtomValue(
    environmentThreadShells.quietThreadShellAtom(threadRef),
    (shell) => shell?.runtime?.activeRunId ?? null,
  );
  const step = useBotStep(threadRef, threadLoaded ? activeRunId : null);
  const label = useBotStepLabel(entry.environmentId, step);
  const minutes = botWorkingMinutes(
    status.kind === "working" ? status.sinceMs : null,
    useNowMinuteMs(),
  );
  const projectTitle = useAtomValue(
    environmentProjects.projectsAtom,
    (projects) =>
      (line.kind === "session"
        ? projects.find(
            (project) =>
              project.environmentId === entry.environmentId &&
              project.id === line.session.projectId,
          )?.title
        : undefined) ?? null,
  );
  switch (status.kind) {
    case "needs-you":
      return m(msg({ context: "status of a bot" })`Needs you`);
    case "offline":
      return machine === null ? m(msg("Offline")) : m(msg`${{ machine }} is offline`);
    case "working":
      return minutes === null
        ? label
        : `${label} · ${formatWorkingDurationLabel(minutes * 60_000, m)}`;
    case "paused":
      return m(msg({ context: "status of a bot" })`Paused`);
    case "ready":
      return botStatusText(line, m, projectTitle);
  }
}
