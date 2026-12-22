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
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { BotMuteButton } from "./BotMuteButton.tsx";
import { BotPauseButton } from "./BotPauseButton.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useBotPresence, useBotScreenActive, useBotStatusText } from "./botPresence.ts";
import { botChatTarget, openBotChat, useRouteBot } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";

/** A quick look from a long press on the strip: the pet, how it is doing, and the usual moves. */
export function BotPeekScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const bottomInset = useBottomInset();
  const entry = useRouteBot(useRoute().params as BotRouteParams);
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.sheetSolid }}>
      <NavigationBar title={{ text: entry?.bot.name ?? m(msg("Bot")) }} />
      <ScrollPage
        gap={16}
        paddingTop={8}
        paddingBottom={bottomInset + 16}
        paddingHorizontal={rem(1.25)}
        background={theme.sheetSolid}
      >
        {entry === null ? (
          <Text fontSize={size("body")} color={theme.muted} textAlign="center">
            {m(msg("This bot is gone."))}
          </Text>
        ) : (
          <BotPeekBody entry={entry} />
        )}
      </ScrollPage>
    </View>
  );
}

function BotPeekBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const navigation = useNavigation();
  const active = useBotScreenActive();
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry);
  const status = useBotStatusText(entry, statusLine);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  return (
    <>
      <View layout={{ alignItems: "center", gap: 12 }}>
        <BotPetAvatar
          pet={pet}
          state={state}
          size={128}
          motion={active ? "auto" : "still"}
          loop={reacting}
          confetti={active && celebrating}
        />
        <Text fontSize={size("footnote")} color={theme.muted} textAlign="center" numberOfLines={2}>
          {status}
        </Text>
      </View>
      <View layout={{ gap: 8 }}>
        <Button
          label={m(msg({ context: "verb, opens a bot's chat" })`Open`)}
          icon="text.bubble"
          tone="primary"
          fullWidth
          onPress={() => {
            navigation.goBack();
            openBotChat(botChatTarget(entry));
          }}
        />
        <View layout={{ flexDirection: "row", gap: 8 }}>
          <View layout={{ flex: 1 }}>
            <BotPauseButton entry={entry} />
          </View>
          <View layout={{ flex: 1 }}>
            <BotMuteButton entry={entry} />
          </View>
        </View>
        <Button
          label={m(msg("Details"))}
          tone="text"
          fullWidth
          onPress={() => {
            navigation.goBack();
            openAppLink({
              kind: "bot",
              environmentId: entry.environmentId,
              botId: entry.bot.id,
            });
          }}
        />
      </View>
    </>
  );
}
