import { useAtomValue } from "@effect/atom-react";
import { botStarters } from "@t3tools/client-runtime/bot-chat";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { msg } from "gt-i18n";
import { useEffect } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useIsFocused } from "../../lib/screenState.ts";
import type { DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, useBotForFormerThread } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentThreadShells, threadEnvironment } from "../../state/threads.ts";
import { type NavigationAction, NavigationBar } from "../../ui/NavigationBar.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { useSafeArea } from "../../ui/safeArea.ts";
import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { BotSendButtons } from "./BotChatNotices.tsx";
import { useBotControls } from "./botControls.ts";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import {
  botThreadRef,
  useBotPresence,
  useBotScreenActive,
  useBotStatusText,
} from "./botPresence.ts";
import { useOpenBotPage } from "./botRoutes.ts";
import { setBotShowWork, useBotShowWork } from "./botShowWork.ts";
import { useBotPet, useBotPetStill } from "./petSprites.ts";
import { useClearBotChat } from "./useClearBotChat.ts";

const SHOW_CHAT_ACTION = "bot-show-chat";

/** Marks the bot's replies seen as they land in its open chat, so its badge counts only new ones. */
function useSeenWhileOpen(entry: EnvironmentBot) {
  const threadRef = botThreadRef(entry);
  const { environmentId, threadId } = threadRef;
  const viewing = useBotScreenActive();
  const finishedAt = useAtomValue(
    environmentThreadShells.quietThreadShellAtom(threadRef),
    (shell) => shell?.latestRun?.completedAt ?? null,
  );
  useEffect(() => {
    if (!viewing || finishedAt === null) return;
    void runAtomCommand(
      appAtomRegistry,
      threadEnvironment.visit,
      { environmentId, input: { threadId, visitedAt: new Date().toISOString() } },
      { reportFailure: false },
    );
  }, [environmentId, finishedAt, threadId, viewing]);
}

/**
 * A bot's chat in its bar: its picture, name and how it is doing, which open its profile, and a
 * menu with what stops it, its work, its settings and clearing the chat. A connection status takes the status line
 * while it lasts.
 */
export function BotThreadBar(props: {
  readonly entry: EnvironmentBot;
  readonly connectionStatus: string | null;
  /** The thread's own buttons that still apply, such as its open browser. */
  readonly actions: ReadonlyArray<NavigationAction>;
  readonly onAction: (id: string) => void;
}) {
  const { entry } = props;
  const m = useMessages();
  const openPage = useOpenBotPage();
  const { statusLine } = useBotPresence(entry);
  const botStatus = useBotStatusText(entry, statusLine, true);
  const showWork = useBotShowWork(entry);
  const { mute, pause } = useBotControls(entry);
  const { canClear, clear } = useClearBotChat(entry);
  const still = useBotPetStill(useBotPet(entry.environmentId, entry.bot.pet));
  useSeenWhileOpen(entry);
  return (
    <NavigationBar
      minimization="automatic"
      title={{
        text: entry.bot.name,
        subtitle: props.connectionStatus ?? botStatus,
        button: {
          label: m(msg("Open profile")),
          image: still,
          onPress: () => openPage("BotProfile", entry),
        },
      }}
      actions={{
        // While the work shows, the way back is in sight.
        items: showWork
          ? [{ id: SHOW_CHAT_ACTION, title: m(msg("Show chat")), systemImage: "text.bubble" }]
          : [],
        onSelect: () => setBotShowWork(entry, false),
      }}
      menu={{
        title: m(msg("More actions")),
        items: [
          {
            id: "bot-pause",
            title: pause.label,
            icon: pause.icon,
            disabled: !pause.allowed || pause.pending,
            onPress: pause.toggle,
          },
          {
            id: "bot-mute",
            title: mute.label,
            icon: mute.icon,
            disabled: !mute.allowed || mute.pending,
            onPress: mute.toggle,
          },
          ...(showWork
            ? []
            : [
                {
                  id: "bot-show-work",
                  title: m(msg("Show work")),
                  icon: "wrench.and.screwdriver",
                  onPress: () => setBotShowWork(entry, true),
                },
              ]),
          ...props.actions.map((action) => ({
            id: action.id,
            title: action.title,
            icon: action.systemImage,
            onPress: () => props.onAction(action.id),
          })),
          {
            id: "bot-settings",
            title: m(msg("Settings")),
            icon: "gearshape",
            onPress: () => openPage("BotSettings", entry),
          },
          {
            id: "bot-clear-chat",
            title: m(msg("Clear chat")),
            icon: "trash",
            destructive: true,
            disabled: !canClear,
            onPress: () => void clear(),
          },
        ],
      }}
    />
  );
}

/** A bot's empty chat: its pet, waving once, and first things to say to it. */
export function BotChatGreeting(props: {
  readonly entry: EnvironmentBot;
  readonly left: number;
  readonly right: number;
}) {
  const { bot, environmentId } = props.entry;
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const vertical = useSafeArea("top");
  const bottomInset = useBottomInset();
  const pet = useBotPet(environmentId, bot.pet);
  const starters = botStarters(bot).map((starter) => {
    switch (starter.kind) {
      case "job":
        return starter.example;
      case "abilities":
        return m(msg("What can you do?"));
      case "every-morning":
        return m(msg("Do this every morning"));
    }
  });
  return (
    <View
      layout={{
        position: "absolute",
        top: vertical.top,
        left: props.left + 24,
        right: props.right + 24,
        bottom: bottomInset + 84,
        justifyContent: "center",
        alignItems: "center",
        gap: 12,
      }}
    >
      <BotPetAvatar pet={pet} state="greeting" size={96} />
      <Text
        fontSize={size("headline")}
        fontWeight="bold"
        color={theme.foreground}
        textAlign="center"
        numberOfLines={0}
        layout={{ marginBottom: 4 }}
      >
        {m(msg`Say hello to ${{ name: bot.name }}`)}
      </Text>
      <BotSendButtons id={`starters:${bot.id}`} texts={starters} centered />
    </View>
  );
}

/**
 * A bot's chat was cleared onto a new thread and this one is going away: open the new one. Returns
 * the bot meanwhile, whose chat this page keeps looking like while the new one slides in.
 */
export function useFollowClearedBotChat(threadRef: ScopedThreadRef): EnvironmentBot | null {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const focused = useIsFocused();
  const cleared = useBotForFormerThread(threadRef);
  const next = cleared === null ? null : cleared.bot.threadId;
  const environmentId = threadRef.environmentId;
  const title = cleared?.bot.name ?? "";
  useEffect(() => {
    if (next === null || !focused) return;
    navigation.replace("Thread", { environmentId, threadId: next, title, subtitle: "" });
  }, [environmentId, focused, navigation, next, title]);
  return cleared;
}
