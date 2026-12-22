import {
  BOT_REACTION_MORE_EMOJIS,
  BOT_REACTION_QUICK_EMOJIS,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import { useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRoutes } from "../../routes.ts";
import { type EnvironmentBot, useBotForThread } from "../../state/bots.ts";
import { Pressable } from "../../ui/Pressable.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MessageMarkdown } from "../thread/MessageMarkdown.tsx";
import { pickBotReaction, useBotReactions } from "./botReactions.ts";

/** Every emoji the user can leave on a message, in a grid. */
export function BotReactionsScreen() {
  const theme = useTheme();
  const bottomInset = useBottomInset();
  const params = useRoute().params as BotRoutes["BotReactions"];
  const entry = useBotForThread(params);
  return (
    <ScrollPage
      paddingTop={8}
      paddingBottom={bottomInset + 24}
      paddingHorizontal={16}
      background={theme.sheetSolid}
    >
      {entry === null ? null : <ReactionGrid entry={entry} target={params} />}
    </ScrollPage>
  );
}

function ReactionGrid(props: {
  readonly entry: EnvironmentBot;
  readonly target: BotRoutes["BotReactions"];
}) {
  const theme = useTheme();
  const navigation = useNavigation();
  const m = useMessages();
  const { pills } = useBotReactions(props.target);
  return (
    <View layout={{ flexDirection: "row", flexWrap: "wrap", justifyContent: "center", gap: 4 }}>
      {[...BOT_REACTION_QUICK_EMOJIS, ...BOT_REACTION_MORE_EMOJIS].map((emoji) => {
        const chosen = pills.some((pill) => pill.emoji === emoji && pill.byUser);
        return (
          <Pressable
            key={emoji}
            onPress={() => {
              navigation.goBack();
              void pickBotReaction(props.entry, props.target, emoji, m);
            }}
            layout={{ width: 48, height: 48, alignItems: "center", justifyContent: "center" }}
            style={{ cornerRadius: 24, ...(chosen ? { background: theme.subtleStrong } : {}) }}
          >
            <Text fontSize={26}>{emoji}</Text>
          </Pressable>
        );
      })}
    </View>
  );
}

/** The whole message, to select part of it: its bubble's long press opens the menu instead. */
export function BotMessageTextScreen() {
  const theme = useTheme();
  const bottomInset = useBottomInset();
  const params = useRoute().params as BotRoutes["BotMessageText"];
  return (
    <ScrollPage
      paddingTop={8}
      paddingBottom={bottomInset + 24}
      paddingHorizontal={20}
      background={theme.sheetSolid}
    >
      <MessageMarkdown threadRef={params} text={params.text} />
    </ScrollPage>
  );
}
