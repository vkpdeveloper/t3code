import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { msg } from "gt-i18n";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";

import { useMessages } from "../../i18n/messages.ts";
import type { DetailRoutes } from "../../routes.ts";
import { botSessionFor, environmentBots, useBotWatcher } from "../../state/bots.ts";
import { useBotThreadNotes } from "../../state/botTags.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import type { HeaderMenu } from "../../ui/NavigationBar.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { botChatTarget, useSelectBotThread } from "./botRoutes.ts";

/** `useCanWatchWithBot` read once, for a row's menu as it opens: a closed one costs the row nothing. */
export function readCanWatchWithBot(threadRef: ScopedThreadRef): boolean {
  const bots = appAtomRegistry.get(environmentBots.environmentBotsAtom);
  return (
    !bots.some((entry) => entry.bot.threadId === threadRef.threadId) &&
    bots.some((entry) =>
      appAtomRegistry.get(serverEnvironment.watchBotThread.permissionAtom(entry.environmentId)),
    )
  );
}

/** "<bot> is watching" in a watched thread's bar: its goal, opening the bot, and the way out. */
export function useBotWatchMenu(threadRef: ScopedThreadRef): HeaderMenu | null {
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const openThread = useSelectBotThread();
  const watcher = useBotWatcher(threadRef);
  const canStop = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(threadRef.environmentId),
  );
  const canEdit = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(threadRef.environmentId),
  );
  // A bot on a machine that cannot reach this one watches through this thread's server.
  const linkedWatcher = useBotThreadNotes(threadRef).watchers[0];
  if (watcher === null && linkedWatcher !== undefined) {
    const name = linkedWatcher.bot.name;
    return {
      id: "bot-watch",
      title: m(msg`${{ name }} is watching`),
      icon: "eye",
      items: [
        {
          id: "bot-linked-watch-stop",
          title: m(msg("Stop watching")),
          subtitle: [linkedWatcher.bot.machine, linkedWatcher.goal].filter(Boolean).join(" · "),
          icon: "eye.slash",
          destructive: true,
          disabled: !canStop,
          onPress: () =>
            void runAtomCommand(appAtomRegistry, serverEnvironment.stopBotThreadWatcher, {
              environmentId: threadRef.environmentId,
              input: { threadId: threadRef.threadId, watcherId: linkedWatcher.id },
            }).then((result) => alertBotFailure(m(msg("Could not stop watching")), result, m)),
        },
      ],
    };
  }
  if (watcher === null) return null;
  const goal = botSessionFor(watcher, threadRef.threadId)?.goal ?? null;
  return {
    id: "bot-watch",
    title: m(msg`${{ name: watcher.bot.name }} is watching`),
    icon: "eye",
    items: [
      {
        id: "bot-watch-open",
        title: watcher.bot.name,
        ...(goal === null ? {} : { subtitle: goal }),
        icon: "bubble.left.and.bubble.right",
        onPress: () => openThread(botChatTarget(watcher)),
      },
      {
        id: "bot-watch-edit-goal",
        title: m(msg("Edit goal")),
        icon: "pencil",
        disabled: !canEdit,
        onPress: () =>
          navigation.push("BotWatch", {
            environmentId: threadRef.environmentId,
            threadId: threadRef.threadId,
            botId: watcher.bot.id,
          }),
      },
      {
        id: "bot-watch-stop",
        title: m(msg("Stop watching")),
        icon: "eye.slash",
        destructive: true,
        disabled: !canStop,
        onPress: () =>
          void runAtomCommand(appAtomRegistry, serverEnvironment.stopBotWatching, {
            environmentId: watcher.environmentId,
            input: { botId: watcher.bot.id, threadId: threadRef.threadId },
          }).then((result) => alertBotFailure(m(msg("Could not stop watching")), result, m)),
      },
    ],
  };
}
