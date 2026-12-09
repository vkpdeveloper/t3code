import { useAtomValue } from "@effect/atom-react";
import { BOT_PET_MOVING_STATES } from "@t3tools/client-runtime/bots";
import { useGT } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import type { AppBarAction } from "../../components/ui/AppBar.types";
import type { EnvironmentBot } from "../../state/bots";
import { BotPetAvatar } from "./BotPetAvatar";
import {
  botEntryKey,
  justCreatedBotKeyAtom,
  useBotLiveActivity,
  useBotPresence,
  useBotStatusText,
} from "./botPresence";
import { useOpenBotPage } from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { useBotUi } from "./botUi";
import { useBotPet } from "./petSprites";

const SETTLED_STATES: ReadonlySet<string> = new Set(["idle", "happy", "sleeping"]);

/**
 * What a bot's chat shows in its bar: the pet reacting live, the name and how it is doing. A run
 * that finishes while the chat is open ends on a happy hop, and a bot made a moment ago waves.
 */
export function useBotThreadHeader(entry: EnvironmentBot): {
  readonly title: string;
  readonly subtitle: string;
  readonly titleContent: ReactNode;
  readonly actions: ReadonlyArray<AppBarAction>;
} {
  const gt = useGT();
  const openPage = useOpenBotPage();
  const active = useBotScreenActive();
  const live = useBotLiveActivity(entry);
  const { state, reacting, statusLine } = useBotPresence(entry, { live });
  const status = useBotStatusText(entry, statusLine);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const key = botEntryKey(entry);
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
  const { available: hasUi } = useBotUi(entry);
  const openProfile = () => openPage("BotProfile", entry);
  const profileAction: AppBarAction = {
    accessibilityLabel: gt`Open bot`,
    icon: "robot",
    onPress: openProfile,
  };
  const pageAction: AppBarAction = {
    accessibilityLabel: gt`Open its page`,
    icon: "macwindow",
    onPress: () => openPage("BotUi", entry),
  };
  return {
    title: entry.bot.name,
    subtitle: status,
    titleContent: (
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`${{ name: entry.bot.name }}, ${{ status }}. Open bot`}
        onPress={openProfile}
        className="flex-row items-center gap-2.5 py-1"
      >
        <BotPetAvatar
          pet={pet}
          state={shown}
          size={40}
          motion={active ? "auto" : "still"}
          loop={reacting}
          once={shown === "happy" || shown === "greeting"}
          replayKey={seen.celebrate}
        />
        <View className="min-w-0 shrink">
          <Text className="font-t3-medium text-lg text-header-foreground" numberOfLines={1}>
            {entry.bot.name}
          </Text>
          <Text className="text-xs text-header-foreground/70" numberOfLines={1}>
            {status}
          </Text>
        </View>
      </Pressable>
    ),
    actions: hasUi ? [pageAction, profileAction] : [profileAction],
  };
}
