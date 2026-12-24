import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import { msg } from "gt-i18n";
import { useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { openAppLink } from "../../navigation/rootNavigation.ts";
import type { BotRouteParams } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { Button } from "../../ui/Button.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { Pressable } from "../../ui/Pressable.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { BUBBLE_RADIUS } from "./botChatContext.ts";
import { BotControlButtons } from "./BotControlButtons.tsx";
import { OkCard } from "./BotOkCard.tsx";
import { useBotOkCards } from "./botOkCards.ts";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import {
  botThreadRef,
  useBotPresence,
  useBotScreenActive,
  useBotStatusText,
} from "./botPresence.ts";
import { botChatTarget, openBotChat, useRouteBot } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";

/** A quick look from a long press on the strip: what it said or asks, and the usual moves. */
export function BotPeekScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const bottomInset = useBottomInset();
  const entry = useRouteBot(useRoute().params as BotRouteParams);
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.sheetSolid }}>
      {entry === null ? (
        <NavigationBar title={{ text: m(msg("Bot")) }} />
      ) : (
        <PeekBar entry={entry} />
      )}
      <ScrollPage
        gap={16}
        paddingTop={8}
        paddingBottom={bottomInset + 16}
        paddingHorizontal={rem(1.25)}
        background={theme.sheetSolid}
      >
        {entry === null ? (
          <Text fontSize={size("body")} color={theme.muted} textAlign="center" numberOfLines={0}>
            {m(msg("This bot was deleted"))}
          </Text>
        ) : (
          <BotPeekBody entry={entry} />
        )}
      </ScrollPage>
    </View>
  );
}

function PeekBar(props: { readonly entry: EnvironmentBot }) {
  const { statusLine } = useBotPresence(props.entry);
  const status = useBotStatusText(props.entry, statusLine);
  return <NavigationBar title={{ text: props.entry.bot.name, subtitle: status }} />;
}

function BotPeekBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const { bot, environmentId } = entry;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const navigation = useNavigation();
  const active = useBotScreenActive();
  const { state, reacting, celebrating } = useBotPresence(entry);
  const pet = useBotPet(environmentId, bot.pet);
  const nowMs = useNowMinuteMs();
  const oldestCard = useBotOkCards(
    environmentId,
    (bot.pendingOks ?? 0) > 0 ? bot.threadId : null,
  ).find((card) => card.status === "pending");
  const openChat = () => {
    navigation.goBack();
    openBotChat(botChatTarget(entry));
  };
  const { lastReply } = bot;
  return (
    <>
      <View
        layout={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: lastReply === undefined ? "center" : "flex-start",
          gap: 12,
        }}
      >
        <BotPetAvatar
          pet={pet}
          state={state}
          size={72}
          motion={active ? "auto" : "still"}
          loop={reacting}
          confetti={active && celebrating}
        />
        {lastReply === undefined ? null : (
          <Pressable
            onPress={openChat}
            layout={{
              flex: 1,
              minWidth: 0,
              gap: 4,
              paddingLeft: 14,
              paddingRight: 14,
              paddingTop: 10,
              paddingBottom: 10,
            }}
            style={{ background: theme.subtle, cornerRadius: BUBBLE_RADIUS }}
          >
            <Text
              fontSize={size("body")}
              color={theme.foreground}
              numberOfLines={4}
              ellipsizeMode="tail"
            >
              {lastReply.text}
            </Text>
            <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
              {formatCompactRelativeTime(lastReply.at, m, nowMs)}
            </Text>
          </Pressable>
        )}
      </View>
      {oldestCard === undefined ? null : (
        <OkCard
          key={oldestCard.id}
          card={oldestCard}
          environmentId={environmentId}
          threadRef={botThreadRef(entry)}
          fullWidth
        />
      )}
      <View layout={{ gap: 8 }}>
        <Button
          label={m(msg({ context: "verb, opens a bot's chat" })`Open`)}
          icon="text.bubble"
          tone={oldestCard === undefined ? "primary" : "secondary"}
          fullWidth
          onPress={openChat}
        />
        <BotControlButtons entry={entry} />
        <Button
          label={m(msg("Profile"))}
          tone="text"
          fullWidth
          onPress={() => {
            navigation.goBack();
            openAppLink({ kind: "bot", environmentId, botId: bot.id });
          }}
        />
      </View>
    </>
  );
}
