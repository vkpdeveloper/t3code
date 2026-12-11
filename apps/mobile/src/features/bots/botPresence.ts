import { useAtomValue } from "@effect/atom-react";
import {
  BOT_AMBIENT_MOTION_MS,
  type BotLiveActivity,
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
import { useMessages } from "gt-react-native";

import { useAppActive } from "../../lib/appState";
import { useDeadlinePassed, useNowMinuteMs } from "../../lib/clock";
import { environmentBotKey, environmentBots, type EnvironmentBot } from "../../state/bots";
import { connectedEnvironmentIdsAtom } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { environmentThreadShells } from "../../state/threads";
import { useProjects, useQuietThreadShell } from "../../state/entities";
import { savedEnvironmentLabelsAtom } from "../../state/use-remote-environment-registry";
import { useQuietThreadVisibleTurnItems } from "../../state/use-thread-detail";
import { botStatusText } from "./botCopy";
import { useBotPetList } from "./petSprites";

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
  }).pipe(Atom.withLabel(`mobile-bot-working-since:${key}`)),
);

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
  const workingSinceMs = useAtomValue(botWorkingSinceAtom(botEntryKey(entry)));
  const sheets = resolveBotPetSheets(useBotPetList(entry.environmentId), entry.bot.pet);
  const foreground = useAppActive();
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
  };
}

/** What the bot's running turn is doing, for its own screen, where the thread is loaded. */
export function useBotLiveActivity(entry: EnvironmentBot): BotLiveActivity | null {
  const ref = botThreadRef(entry);
  const shell = useQuietThreadShell(ref);
  const items = useQuietThreadVisibleTurnItems(ref);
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
}).pipe(Atom.withLabel("mobile-bots-unread-total"));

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
  const projects = useProjects();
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
  Atom.withLabel("mobile-just-created-bot"),
);
