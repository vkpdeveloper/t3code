import { useAtomValue } from "@effect/atom-react";
import { StackActions, useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { useGT } from "gt-react-native";
import { View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { FitSheet } from "../../components/ui/FitSheet";
import { SheetHeader } from "../../components/ui/SheetHeader";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotMuteButton } from "./BotMuteButton";
import { useBotPresence, useBotStatusText } from "./botPresence";
import { botRouteParams, useOpenBotThread, useRouteBot, type BotRouteParams } from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { useBotPet } from "./petSprites";

/** A quick look from a long press on the strip: the pet, how it is doing, and the usual moves. */
export function BotPeekSheet(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  const navigation = useNavigation();
  const entry = useRouteBot(props.route.params);
  return (
    <FitSheet
      header={
        <SheetHeader title={entry?.bot.name ?? gt`Bot`} onClose={() => navigation.goBack()} />
      }
      showsVerticalScrollIndicator={false}
      contentContainerClassName="items-center gap-4 px-5 pt-2"
    >
      {entry === null ? (
        <Text className="py-6 text-base text-foreground-muted">{gt`This bot is gone.`}</Text>
      ) : (
        <BotPeekBody entry={entry} />
      )}
    </FitSheet>
  );
}

function BotPeekBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const navigation = useNavigation();
  const openThread = useOpenBotThread();
  const active = useBotScreenActive();
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry);
  const status = useBotStatusText(entry, statusLine);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused, "bot pause");
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  return (
    <>
      <BotPetAvatar
        pet={pet}
        state={state}
        size={128}
        motion={active ? "auto" : "still"}
        loop={reacting}
        confetti={active && celebrating}
      />
      <View className="w-full items-center gap-0.5">
        <Text className="text-center font-t3-medium text-xl text-foreground" numberOfLines={2}>
          {entry.bot.name}
        </Text>
        <Text className="text-center text-sm text-foreground-muted" numberOfLines={2}>
          {status}
        </Text>
      </View>
      <View className="w-full gap-2">
        <Button
          label={gt({ context: "verb, opens a bot's chat" })`Open`}
          icon="text.bubble"
          tone="primary"
          fullWidth
          onPress={() => {
            navigation.goBack();
            openThread({ environmentId: entry.environmentId, threadId: entry.bot.threadId });
          }}
        />
        <View className="flex-row gap-2">
          <View className="flex-1">
            <Button
              label={entry.bot.paused ? gt`Resume` : gt`Pause`}
              icon={entry.bot.paused ? "play" : "pause"}
              tone="secondary"
              fullWidth
              disabled={!canOperate}
              onPress={() =>
                void setPaused({
                  environmentId: entry.environmentId,
                  input: { botId: entry.bot.id, paused: !entry.bot.paused },
                })
              }
            />
          </View>
          <View className="flex-1">
            <BotMuteButton entry={entry} />
          </View>
        </View>
      </View>
      <Button
        label={gt`Details`}
        tone="text"
        onPress={() =>
          navigation.dispatch(StackActions.replace("BotProfile", botRouteParams(entry)))
        }
      />
    </>
  );
}
