import { useAtomValue } from "@effect/atom-react";
import { BOT_PET_MOVING_STATES } from "@t3tools/client-runtime/bots";
import { leadBotPetJob } from "@t3tools/contracts/botPets";
import { useGT, useMessages } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import type { AppBarAction } from "../../components/ui/AppBar.types";
import { cn } from "../../lib/cn";
import type { EnvironmentBot } from "../../state/bots";
import { botStatuses } from "../../state/botStatus";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotShowWork } from "./botChat";
import { useBotPetJobs } from "./BotPetJobs";
import { petJobSummary } from "./petCopy";
import {
  botEntryKey,
  justCreatedBotKeyAtom,
  useBotLive,
  useBotPresence,
  useBotStatusText,
  useOpenGreeting,
} from "./botPresence";
import { useOpenBotPage } from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { useBotPet } from "./petSprites";
import { useBotMute, useBotPause } from "./useBotSwitches";
import { useClearBotChat } from "./useClearBotChat";

const SETTLED_STATES: ReadonlySet<string> = new Set(["idle", "happy", "sleeping"]);
/**
 * What a bot's chat shows in its bar: the pet reacting live, the name and how it is doing. A run
 * that finishes while the chat is open ends on a happy hop, and the pet says hello in its mood
 * when the chat opens. A connection status, such as syncing, takes the status line while it lasts.
 */
export function useBotThreadHeader(
  entry: EnvironmentBot,
  connection: { readonly statusLabel: string | null; readonly statusAccent: boolean },
): {
  readonly title: string;
  readonly subtitle: string;
  readonly subtitleAccent: boolean;
  readonly titleContent: ReactNode;
  readonly actions: ReadonlyArray<AppBarAction>;
} {
  const gt = useGT();
  const openPage = useOpenBotPage();
  const active = useBotScreenActive();
  const live = useBotLive(entry);
  const opening = useOpenGreeting(entry);
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry, {
    live: live.activity,
    greeting: opening,
  });
  const botStatus = useBotStatusText(entry, statusLine, live.step);
  const m = useMessages();
  // One job fits here; the bot's profile lists them all.
  const petJob = leadBotPetJob(useBotPetJobs(entry.environmentId, entry.bot.pet));
  // The job leads, so a long status cannot push it out of the one-line subtitle.
  const ownStatus = petJob === undefined ? botStatus : `${m(petJobSummary(petJob))} · ${botStatus}`;
  const key = botEntryKey(entry);
  // Names the machine that is away, which says more than the connection's own words.
  const offline = useAtomValue(botStatuses.statusAtom(key)).kind === "offline";
  const connectionStatus = offline ? null : connection.statusLabel;
  const status = connectionStatus ?? ownStatus;
  const statusAccent = connectionStatus !== null && connection.statusAccent;
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const justCreated = useAtomValue(justCreatedBotKeyAtom) === key;
  // Derived from the previous state in render, so a finished reply plays "happy" once.
  const [seen, setSeen] = useState({ state, celebrate: 0 });
  if (seen.state !== state) {
    const finished = BOT_PET_MOVING_STATES.has(seen.state) && SETTLED_STATES.has(state);
    setSeen({ state, celebrate: finished ? seen.celebrate + 1 : 0 });
  }
  const shown =
    justCreated && !BOT_PET_MOVING_STATES.has(state)
      ? "greeting"
      : seen.celebrate > 0 && seen.state === state
        ? "happy"
        : state;
  const pause = useBotPause(entry);
  const pauseAction: AppBarAction = {
    accessibilityLabel: pause.on ? gt`Resume` : gt`Pause`,
    icon: pause.on ? "play" : "pause",
    onPress: pause.toggle,
    disabled: !pause.canChange || pause.pending,
    overflowOnly: true,
  };
  const mute = useBotMute(entry);
  const muteAction: AppBarAction = {
    accessibilityLabel: mute.on ? gt`Unmute` : gt`Mute`,
    icon: mute.on ? "bell" : "bell.slash",
    onPress: mute.toggle,
    disabled: !mute.canChange || mute.pending,
    overflowOnly: true,
  };
  const [showWork, setShowWork] = useBotShowWork(entry);
  const workAction: AppBarAction = {
    accessibilityLabel: showWork ? gt`Show chat` : gt`Show work`,
    icon: showWork ? "text.bubble" : "wrench.and.screwdriver",
    onPress: () => setShowWork(!showWork),
    overflowOnly: true,
  };
  const settingsAction: AppBarAction = {
    accessibilityLabel: gt`Settings`,
    icon: "gearshape",
    onPress: () => openPage("BotSettings", entry),
    overflowOnly: true,
  };
  const { canClear, clear } = useClearBotChat(entry);
  const clearAction: AppBarAction = {
    accessibilityLabel: gt`Clear chat`,
    icon: "trash",
    onPress: clear,
    disabled: !canClear,
    destructive: true,
    overflowOnly: true,
  };
  const openProfile = () => openPage("BotProfile", entry);
  const profileAction: AppBarAction = {
    accessibilityLabel: gt`Profile`,
    icon: "robot",
    onPress: openProfile,
  };
  return {
    title: entry.bot.name,
    subtitle: status,
    subtitleAccent: statusAccent,
    titleContent: (
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`${{ name: entry.bot.name }}, ${{ status }}. Opens its profile`}
        onPress={openProfile}
        className="min-h-11 flex-row items-center gap-2.5 active:opacity-70"
      >
        <BotPetAvatar
          pet={pet}
          state={shown}
          size={36}
          motion={active ? "auto" : "still"}
          loop={reacting}
          once={shown === "happy" || shown === "greeting"}
          replayKey={seen.celebrate}
          confetti={active && celebrating}
        />
        <View className="min-w-0 shrink">
          <Text className="font-t3-medium text-lg text-header-foreground" numberOfLines={1}>
            {entry.bot.name}
          </Text>
          <Text
            className={cn("text-xs", statusAccent ? "text-primary-text" : "text-foreground-muted")}
            numberOfLines={1}
          >
            {status}
          </Text>
        </View>
      </Pressable>
    ),
    actions: [profileAction, pauseAction, muteAction, workAction, settingsAction, clearAction],
  };
}
