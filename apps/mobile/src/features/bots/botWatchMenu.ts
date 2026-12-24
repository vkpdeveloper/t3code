import { useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { useGT, useMessages } from "gt-react-native";

import type { AppBarMenu } from "../../components/ui/AppBar.types";
import { botSessionFor, useBotWatcher } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { useBotThreadNotes } from "../../state/botTags";
import { alertBotFailure } from "./botFailureAlert";
import { useOpenBotThread } from "./botRoutes";

/** "<bot> is watching" in a watched thread's bar: its goal, opening the bot, and the way out. */
export function useBotWatchMenu(threadRef: ScopedThreadRef): AppBarMenu | null {
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const openThread = useOpenBotThread();
  const watcher = useBotWatcher(threadRef);
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching, "bot stop watching");
  const canStop = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(threadRef.environmentId),
  );
  const canEdit = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(threadRef.environmentId),
  );
  // A bot on a machine that cannot reach this one watches through this thread's server.
  const linkedWatcher = useBotThreadNotes(threadRef).watchers[0];
  const stopLinkedWatcher = useAtomCommand(
    serverEnvironment.stopBotThreadWatcher,
    "bot stop thread watcher",
  );
  if (watcher === null && linkedWatcher !== undefined) {
    const name = linkedWatcher.bot.name;
    return {
      title: gt`${{ name }} is watching`,
      icon: "eye",
      status: gt`${{ name }} is watching`,
      separateBackground: false,
      items: [
        {
          id: "bot-linked-watch-stop",
          title: gt`Stop watching`,
          subtitle: [linkedWatcher.bot.machine, linkedWatcher.goal].filter(Boolean).join(" · "),
          icon: "eye.slash",
          destructive: true,
          disabled: !canStop,
          onPress: () =>
            void stopLinkedWatcher({
              environmentId: threadRef.environmentId,
              input: { threadId: threadRef.threadId, watcherId: linkedWatcher.id },
            }).then((result) => alertBotFailure(gt`Could not stop watching`, result, m)),
        },
      ],
    };
  }
  if (watcher === null) return null;
  const goal = botSessionFor(watcher, threadRef.threadId)?.goal ?? null;
  return {
    title: gt`${{ name: watcher.bot.name }} is watching`,
    icon: "eye",
    status: gt`${{ name: watcher.bot.name }} is watching`,
    separateBackground: false,
    items: [
      {
        id: "bot-watch-open",
        title: watcher.bot.name,
        subtitle: goal ?? undefined,
        icon: "bubble.left.and.bubble.right",
        onPress: () =>
          openThread({ environmentId: watcher.environmentId, threadId: watcher.bot.threadId }),
      },
      {
        id: "bot-watch-edit-goal",
        title: gt`Edit goal`,
        icon: "pencil",
        disabled: !canEdit,
        onPress: () =>
          navigation.navigate("BotWatch", {
            environmentId: threadRef.environmentId,
            threadId: threadRef.threadId,
            botId: watcher.bot.id,
          }),
      },
      {
        id: "bot-watch-stop",
        title: gt`Stop watching`,
        icon: "eye.slash",
        destructive: true,
        disabled: !canStop,
        onPress: () =>
          void stopWatching({
            environmentId: watcher.environmentId,
            input: { botId: watcher.bot.id, threadId: threadRef.threadId },
          }).then((result) => alertBotFailure(gt`Could not stop watching`, result, m)),
      },
    ],
  };
}
