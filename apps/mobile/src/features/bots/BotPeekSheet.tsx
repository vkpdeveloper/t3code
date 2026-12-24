import { StackActions, useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { useGT } from "gt-react-native";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { FitSheet } from "../../components/ui/FitSheet";
import { SheetHeader } from "../../components/ui/SheetHeader";
import type { EnvironmentBot } from "../../state/bots";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotMuteButton } from "./BotMuteButton";
import { BotOkCardBox, useBotOkCards } from "./BotOkCards";
import { useMissingBotReason } from "./BotPage";
import { BotPauseButton } from "./BotPauseButton";
import { useBotPresence, useBotStatusText } from "./botPresence";
import { botRouteParams, useOpenBotThread, useRouteBot, type BotRouteParams } from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { useBotTimeLabel } from "./botTime";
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
        <MissingBot environmentId={EnvironmentId.make(props.route.params.environmentId)} />
      ) : (
        <BotPeekBody entry={entry} />
      )}
    </FitSheet>
  );
}

function MissingBot(props: { readonly environmentId: EnvironmentId }) {
  const { title } = useMissingBotReason(props.environmentId);
  return <Text className="py-6 text-base text-foreground-muted">{title}</Text>;
}

function BotPeekBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const navigation = useNavigation();
  const openThread = useOpenBotThread();
  // The app's toast would sit behind this sheet, so what a switch means is said here.
  const [said, setSaid] = useState<string | null>(null);
  const openChat = () => {
    navigation.goBack();
    openThread({ environmentId: entry.environmentId, threadId: entry.bot.threadId });
  };
  return (
    <>
      <BotPeekStatus entry={entry} />
      <BotPeekLastReply entry={entry} onPress={openChat} />
      <BotPeekCard entry={entry} />
      <View className="w-full gap-2">
        <Button
          label={gt({ context: "verb, opens a bot's chat" })`Open`}
          icon="text.bubble"
          // A card's own "Do it" leads while one waits.
          tone={(entry.bot.pendingOks ?? 0) > 0 ? "secondary" : "primary"}
          fullWidth
          onPress={openChat}
        />
        <View className="flex-row gap-2">
          <View className="flex-1">
            <BotPauseButton entry={entry} say={setSaid} />
          </View>
          <View className="flex-1">
            <BotMuteButton entry={entry} say={setSaid} />
          </View>
        </View>
        {said === null ? null : (
          <Text
            accessibilityLiveRegion="polite"
            className="text-center text-sm text-foreground-muted"
          >
            {said}
          </Text>
        )}
      </View>
      <Button
        label={gt`Profile`}
        tone="text"
        onPress={() =>
          navigation.dispatch(StackActions.replace("BotProfile", botRouteParams(entry)))
        }
      />
    </>
  );
}

function BotPeekStatus(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const active = useBotScreenActive();
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry);
  const status = useBotStatusText(entry, statusLine);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  return (
    <View className="w-full flex-row items-center gap-3">
      <BotPetAvatar
        pet={pet}
        state={state}
        size={72}
        motion={active ? "auto" : "still"}
        loop={reacting}
        confetti={active && celebrating}
      />
      <Text className="min-w-0 flex-1 text-base text-foreground-secondary" numberOfLines={2}>
        {status}
      </Text>
    </View>
  );
}

function BotPeekLastReply(props: { readonly entry: EnvironmentBot; readonly onPress: () => void }) {
  const timeLabel = useBotTimeLabel();
  const { lastReply } = props.entry.bot;
  if (lastReply === undefined) return null;
  return (
    <Pressable
      accessibilityRole="button"
      onPress={props.onPress}
      className="w-full gap-1 rounded-[20px] border-continuous bg-bot-bubble px-4 py-3 active:opacity-70"
    >
      <Text className="text-base text-foreground" numberOfLines={4}>
        {lastReply.text}
      </Text>
      <Text className="text-xs tabular-nums text-foreground-muted">{timeLabel(lastReply.at)}</Text>
    </Pressable>
  );
}

/** The oldest card that waits for the user. It stays once answered, with what became of it. */
function BotPeekCard(props: { readonly entry: EnvironmentBot }) {
  const { bot, environmentId } = props.entry;
  const [heldId, setHeldId] = useState<string | null>(null);
  const waiting = (bot.pendingOks ?? 0) > 0;
  const cards = useBotOkCards(environmentId, waiting || heldId !== null ? bot.threadId : null);
  const card =
    cards.find((candidate) => candidate.id === heldId) ??
    cards.find((candidate) => candidate.status === "pending");
  if (card !== undefined && card.id !== heldId) setHeldId(card.id);
  if (card === undefined) return null;
  return <BotOkCardBox environmentId={environmentId} card={card} detailLines={3} />;
}
