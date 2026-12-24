import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { leadBotPetJob } from "@t3tools/contracts/botPets";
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
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useBotPetJobs } from "./BotPetJobs.tsx";
import {
  botThreadRef,
  useBotLiveActivity,
  useBotPresence,
  useBotScreenActive,
  useBotStatusText,
} from "./botPresence.ts";
import { useOpenBotPage } from "./botRoutes.ts";
import { setBotShowWork, useBotShowWork } from "./botShowWork.ts";
import { petJobSummary } from "./petCopy.ts";
import { useBotPet } from "./petSprites.ts";
import { useClearBotChat } from "./useClearBotChat.ts";

const PROFILE_ACTION = "bot-profile";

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
 * A bot's chat in its bar: the name and how it is doing, its profile, and a menu with its settings,
 * its work and clearing the chat. A connection status takes the status line while it lasts.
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
  const live = useBotLiveActivity(entry);
  const { statusLine } = useBotPresence(entry, { live });
  const botStatus = useBotStatusText(entry, statusLine);
  // One job fits here; the bot's profile lists them all.
  const petJob = leadBotPetJob(useBotPetJobs(entry.environmentId, entry.bot.pet));
  const showWork = useBotShowWork(entry);
  const { canClear, clear } = useClearBotChat(entry);
  useSeenWhileOpen(entry);
  return (
    <NavigationBar
      minimization="automatic"
      title={{
        text: entry.bot.name,
        // The job leads, so a long status cannot push it out of the one line.
        subtitle:
          props.connectionStatus ??
          (petJob === undefined ? botStatus : `${m(petJobSummary(petJob))} · ${botStatus}`),
      }}
      actions={{
        items: [
          ...props.actions,
          { id: PROFILE_ACTION, title: m(msg("Open bot")), systemImage: "person.crop.circle" },
        ],
        onSelect: (id) => {
          if (id === PROFILE_ACTION) openPage("BotProfile", entry);
          else props.onAction(id);
        },
      }}
      menu={{
        title: m(msg("More actions")),
        items: [
          {
            id: "bot-settings",
            title: m(msg("Settings")),
            icon: "gearshape",
            onPress: () => openPage("BotSettings", entry),
          },
          {
            id: "bot-show-work",
            title: showWork ? m(msg("Show chat")) : m(msg("Show work")),
            icon: showWork ? "text.bubble" : "wrench.and.screwdriver",
            onPress: () => setBotShowWork(entry, !showWork),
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

/** A bot's empty chat: its pet, waving once. */
export function BotChatGreeting(props: {
  readonly entry: EnvironmentBot;
  readonly left: number;
  readonly right: number;
}) {
  const { bot, environmentId } = props.entry;
  const theme = useTheme();
  const m = useMessages();
  const vertical = useSafeArea("top");
  const bottomInset = useBottomInset();
  const pet = useBotPet(environmentId, bot.pet);
  return (
    <View
      isUserInteractionEnabled={false}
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
        fontSize={18}
        fontWeight="bold"
        color={theme.foreground}
        textAlign="center"
        numberOfLines={0}
      >
        {m(msg`Say hello to ${{ name: bot.name }}`)}
      </Text>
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
