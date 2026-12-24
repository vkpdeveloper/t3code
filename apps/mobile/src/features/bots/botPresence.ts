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
  resolveBotPetSheets,
  resolveBotPresence,
  resolveBotStatusLine,
} from "@t3tools/client-runtime/bots";
import { botWorkingMinutes } from "@t3tools/client-runtime/bot-status";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { type BotStep, botStep } from "@t3tools/shared/botChatActivity";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";
import { useEffect, useState } from "react";

import { useAppActive } from "../../lib/appState";
import { useDeadlinePassed, useNowMinuteMs } from "../../lib/clock";
import { environmentBotKey, environmentBots, type EnvironmentBot } from "../../state/bots";
import { botStatuses } from "../../state/botStatus";
import { connectedEnvironmentIdsAtom } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { environmentThreadShells } from "../../state/threads";
import { useProjects, useQuietThreadShell } from "../../state/entities";
import { savedEnvironmentLabelsAtom } from "../../state/use-remote-environment-registry";
import { useQuietVisibleTurnItems } from "../../state/use-thread-detail";
import { appAtomRegistry } from "../../state/atom-registry";
import { botStatusText } from "./botCopy";
import { botPetMoments } from "./petMoments";
import { useBotPetList } from "./petSprites";
import { useBotStepLabel } from "./useBotStepLabel";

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
  }).pipe(Atom.withLabel(`mobile-bot-replying:${key}`)),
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
  }).pipe(Atom.withLabel(`mobile-bot-pet-events:${key}`));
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
  const shell = useQuietThreadShell(ref);
  const nowMs = useNowMinuteMs();
  const reaction = useAtomValue(environmentBots.botReactionAtom(botEntryKey(entry)));
  const replying = useAtomValue(botReplyingAtom(threadKey(ref)));
  const workingSinceMs = useAtomValue(botStatuses.workingSinceAtom(botEntryKey(entry)));
  const sessionsNeedYou = useAtomValue(botStatuses.sessionsNeedYouAtom(botEntryKey(entry)));
  const sheets = resolveBotPetSheets(useBotPetList(entry.environmentId), entry.bot.pet);
  const foreground = useAppActive();
  const momentKey = botEntryKey(entry);
  const events = useAtomValue(botPetEventsAtom(momentKey));
  const playing = useAtomValue(botPetMoments.playingAtom(momentKey));
  const momentDone = useDeadlinePassed(
    playing === null ? null : playing.startedAtMs + BOT_PET_MOMENT_MS,
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- records on this phone which wins and losses its pet played, so none plays twice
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
    sessionsNeedYou,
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

/** True for a moment after a bot's chat opens, when its pet says hello in its mood. */
export function useOpenGreeting(entry: EnvironmentBot): boolean {
  const key = botEntryKey(entry);
  const readOpened = () => ({ key, atMs: Date.now() });
  const [opened, setOpened] = useState(readOpened);
  // Read in the updater: the compiler caches a bare `Date.now()` in render.
  if (opened.key !== key) setOpened(readOpened);
  return !useDeadlinePassed(opened.atMs + BOT_AMBIENT_MOTION_MS);
}

/** What the bot's running turn is doing, for its own screens, where the thread is loaded. */
export function useBotLive(entry: EnvironmentBot): {
  readonly activity: BotLiveActivity | null;
  readonly step: BotStep | null;
} {
  const ref = botThreadRef(entry);
  const shell = useQuietThreadShell(ref);
  const items = useQuietVisibleTurnItems(ref);
  const runId = shell?.runtime?.activeRunId ?? null;
  const activity = botLiveActivity(items, runId);
  // These rows leave a streaming reply's text out, without which its step reads as thinking.
  return { activity, step: activity === "reply" ? { kind: "writing" } : botStep(items, runId) };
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
}).pipe(Atom.withLabel("mobile-bot-machine-label-keys"));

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
}).pipe(Atom.withLabel("mobile-bot-environments"));

export function useBotEnvironments(): ReadonlyArray<BotEnvironment> {
  return useAtomValue(botEnvironmentsAtom);
}

/** A machine's name, also while it is away. */
export function useEnvironmentLabel(environmentId: EnvironmentId): string | null {
  const labels = useAtomValue(savedEnvironmentLabelsAtom);
  const config = useAtomValue(serverEnvironment.configValueAtom(environmentId));
  return config?.environment.label ?? labels.get(environmentId) ?? null;
}

/** The machine's name, for a bot whose name another machine's bot shares; null otherwise. */
export function useBotMachineLabel(entry: EnvironmentBot): string | null {
  const keys = useAtomValue(botMachineLabelKeysAtom);
  const label = useEnvironmentLabel(entry.environmentId);
  return keys.has(botEntryKey(entry)) ? label : null;
}

/** How long work that began at `sinceMs` has gone, once it passes a minute. */
export function useWorkingMinutesLabel(sinceMs: number | null, live = true): string | null {
  const m = useMessages();
  const minutes = botWorkingMinutes(sinceMs, useNowMinuteMs(live && sinceMs !== null));
  return minutes === null ? null : formatWorkingDurationLabel(minutes * 60_000, m);
}

/** The bot's one status in words. `step` is what it does now, where its thread is loaded. */
export function useBotStatusText(
  entry: EnvironmentBot,
  line: BotStatusLine,
  step: BotStep | null = null,
): string {
  const gt = useGT();
  const m = useMessages();
  const projects = useProjects();
  const status = useAtomValue(botStatuses.statusAtom(botEntryKey(entry)));
  const machine = useEnvironmentLabel(entry.environmentId);
  const doing = useBotStepLabel(entry.environmentId, step);
  const minutes = useWorkingMinutesLabel(status.kind === "working" ? status.sinceMs : null);
  switch (status.kind) {
    case "offline":
      return machine === null
        ? gt({ context: "status of a bot" })`Offline`
        : gt`${{ machine }} is offline`;
    case "working":
      return minutes === null ? doing : `${doing} · ${minutes}`;
    default:
      return botStatusText(
        status.kind === "needs-you" ? { kind: "needs-you" } : line,
        m,
        (projectId) =>
          projects.find(
            (project) => project.environmentId === entry.environmentId && project.id === projectId,
          )?.title ?? null,
      );
  }
}

/** A bot just made on this phone, whose pet says hello when its chat first opens. */
export const justCreatedBotKeyAtom = Atom.make<string | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("mobile-just-created-bot"),
);
