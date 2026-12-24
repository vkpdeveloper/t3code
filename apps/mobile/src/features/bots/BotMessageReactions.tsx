import { useAtomValue } from "@effect/atom-react";
import {
  BOT_REACTION_MORE_EMOJIS,
  BOT_REACTION_QUICK_EMOJIS,
  type BotMessageReactionPill,
  type BotMessageReactionTarget,
  createBotMessageReactionAtoms,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import type { EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts/baseSchemas";
import * as Haptics from "../../lib/haptics";
import { useGT, useMessages } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Pressable, ScrollView, type StyleProp, View, type ViewStyle } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Sheet } from "../../components/ui/Sheet";
import { cn } from "../../lib/cn";
import { type EnvironmentBot, useBotForThread } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import {
  type MessageMenuOptions,
  MessageMenuPressable,
  useMessageMenu,
} from "../threads/MessageMenu";
import { alertBotFailure } from "./botFailureAlert";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);
// The badge's ring takes the screen's color so it reads as cut out of the bubble's edge, and it
// overlaps the bubble's bottom while still taking room so the next row clears it.
const BADGE =
  "-mt-2.5 h-6 flex-row items-center gap-0.5 rounded-full border-2 border-screen bg-bot-bubble px-1";

/** Who left a reaction, in words. */
function useReactionAuthor(entry: EnvironmentBot) {
  const gt = useGT();
  return (pill: BotMessageReactionPill) =>
    pill.byUser && pill.byBot
      ? gt`You and ${{ name: entry.bot.name }}`
      : pill.byUser
        ? gt`You`
        : entry.bot.name;
}

function useReactionLabel(entry: EnvironmentBot) {
  const gt = useGT();
  const who = useReactionAuthor(entry);
  return (pills: ReadonlyArray<BotMessageReactionPill>) =>
    pills.map((pill) => gt`${{ name: who(pill) }} reacted ${{ emoji: pill.emoji }}`).join(", ");
}

/**
 * Reactions on the user's own message in a bot's chat: just the emoji, on the bubble's bottom
 * corner, with who reacted in its label and a long press. Place it right after the bubble.
 * Renders nothing in any other thread.
 */
export function BotMessageTapback(props: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
}) {
  const entry = useBotForThread({ environmentId: props.environmentId, threadId: props.threadId });
  if (entry === null) return null;
  return <BotMessageTapbackFor {...props} entry={entry} />;
}

function BotMessageTapbackFor(props: {
  readonly entry: EnvironmentBot;
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
}) {
  const gt = useGT();
  const label = useReactionLabel(props.entry);
  const { pills, canReact, pick } = useReactToBotMessage(props.entry, props);
  const [whoOpen, setWhoOpen] = useState(false);
  if (pills.length === 0) return null;
  return (
    <>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label(pills)}
        accessibilityHint={gt`Long press to see who reacted`}
        delayLongPress={350}
        hitSlop={10}
        onLongPress={() => {
          void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
          setWhoOpen(true);
        }}
        className={cn(BADGE, "mr-3 self-end")}
      >
        <BadgeEmoji pills={pills} />
      </Pressable>
      {whoOpen ? (
        <WhoReactedSheet
          entry={props.entry}
          pills={pills}
          canRemove={canReact}
          onRemove={(emoji) => void pick(emoji)}
          onClose={() => setWhoOpen(false)}
        />
      ) : null}
    </>
  );
}

function BadgeEmoji(props: { readonly pills: ReadonlyArray<BotMessageReactionPill> }) {
  return props.pills.map((pill) => (
    <Text key={pill.emoji} className="text-sm">
      {pill.emoji}
    </Text>
  ));
}

// The user's emoji on one message: what is there, and toggling one on or off.
function useReactToBotMessage(entry: EnvironmentBot, target: BotMessageReactionTarget) {
  const gt = useGT();
  const m = useMessages();
  const pills = useAtomValue(reactionAtoms.messageReactionsAtom(target));
  const canReact = useAtomValue(
    serverEnvironment.reactToBotMessage.permissionAtom(target.environmentId),
  );
  const reactToMessage = useAtomCommand(serverEnvironment.reactToBotMessage, "bot react");
  const pick = async (emoji: string) => {
    void Haptics.selectionAsync();
    const existing = pills.find((pill) => pill.emoji === emoji);
    const result = await reactToMessage({
      environmentId: target.environmentId,
      input: {
        botId: entry.bot.id,
        threadId: target.threadId,
        messageId: target.messageId,
        emoji,
        on: existing?.byUser !== true,
      },
    });
    alertBotFailure(gt`Could not react`, result, m);
  };
  return { pills, canReact, pick };
}

/** Each emoji on a message with who left it; the user's own come off from here. */
function WhoReactedSheet(props: {
  readonly entry: EnvironmentBot;
  readonly pills: ReadonlyArray<BotMessageReactionPill>;
  readonly canRemove: boolean;
  readonly onRemove: (emoji: string) => void;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  const who = useReactionAuthor(props.entry);
  return (
    <Sheet title={gt`Reactions`} onClose={props.onClose}>
      <ScrollView
        contentInsetAdjustmentBehavior="automatic"
        contentContainerClassName="gap-1 px-4 pt-2"
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
      >
        {props.pills.map((pill) => (
          <View key={pill.emoji} className="min-h-14 flex-row items-center gap-3">
            <Text className="text-2xl" accessibilityElementsHidden importantForAccessibility="no">
              {pill.emoji}
            </Text>
            <Text
              className="min-w-0 flex-1"
              numberOfLines={1}
              accessibilityLabel={gt`${{ name: who(pill) }} reacted ${{ emoji: pill.emoji }}`}
            >
              {who(pill)}
            </Text>
            {props.canRemove && pill.byUser ? (
              <Button
                label={gt({ context: "verb, takes back the user's own reaction" })`Remove`}
                accessibilityLabel={gt`Remove your ${{ emoji: pill.emoji }} reaction`}
                tone="secondary"
                size="compact"
                onPress={() => props.onRemove(pill.emoji)}
              />
            ) : null}
          </View>
        ))}
      </ScrollView>
    </Sheet>
  );
}

/** Every emoji the picker offers, in a grid. */
export function BotReactionSheet(props: {
  readonly chosen: ReadonlySet<string>;
  readonly onPick: (emoji: string) => void;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  return (
    <Sheet title={gt`Reactions`} onClose={props.onClose}>
      <ScrollView
        contentInsetAdjustmentBehavior="automatic"
        contentContainerClassName="flex-row flex-wrap justify-center gap-1 px-4 pt-2"
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
      >
        {[...BOT_REACTION_QUICK_EMOJIS, ...BOT_REACTION_MORE_EMOJIS].map((emoji) => (
          <Pressable
            key={emoji}
            accessibilityRole="button"
            accessibilityLabel={emoji}
            accessibilityState={{ selected: props.chosen.has(emoji) }}
            onPress={() => props.onPick(emoji)}
            className={cn(
              "size-12 items-center justify-center rounded-full active:bg-subtle-strong",
              props.chosen.has(emoji) && "bg-subtle-strong",
            )}
          >
            <Text className="text-2xl">{emoji}</Text>
          </Pressable>
        ))}
      </ScrollView>
    </Sheet>
  );
}

/**
 * A bot reply's bubble with its reactions, as in a messenger: a long press opens the message menu
 * with a row of emoji over the message, and its reactions sit on its bottom corner. Outside a
 * bot's own chat, or without leave to react, the menu has no emoji.
 */
export function BotReplyReactable(props: {
  readonly target: BotMessageReactionTarget;
  readonly menu: MessageMenuOptions;
  readonly bubbleClassName: string;
  readonly bubbleStyle: StyleProp<ViewStyle>;
  readonly children: ReactNode;
}) {
  const entry = useBotForThread({
    environmentId: props.target.environmentId,
    threadId: props.target.threadId,
  });
  if (entry === null) {
    return (
      <MessageMenuPressable
        menu={props.menu}
        className={props.bubbleClassName}
        style={props.bubbleStyle}
      >
        {props.children}
      </MessageMenuPressable>
    );
  }
  return <BotReplyReactableFor {...props} entry={entry} />;
}

function BotReplyReactableFor(props: {
  readonly entry: EnvironmentBot;
  readonly target: BotMessageReactionTarget;
  readonly menu: MessageMenuOptions;
  readonly bubbleClassName: string;
  readonly bubbleStyle: StyleProp<ViewStyle>;
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const label = useReactionLabel(props.entry);
  const { pills, canReact, pick } = useReactToBotMessage(props.entry, props.target);
  const [moreOpen, setMoreOpen] = useState(false);
  const [whoOpen, setWhoOpen] = useState(false);
  const chosen = new Set(pills.filter((pill) => pill.byUser).map((pill) => pill.emoji));
  const { attach, open, element } = useMessageMenu({
    ...props.menu,
    ...(canReact
      ? {
          reactions: {
            chosen,
            onPick: (emoji: string) => void pick(emoji),
            onMore: () => setMoreOpen(true),
          },
        }
      : {}),
  });

  return (
    <>
      <Pressable
        ref={attach}
        collapsable={false}
        accessibilityHint={
          canReact ? gt`Long press for reactions and more` : gt`Long press for more options`
        }
        delayLongPress={350}
        onLongPress={open}
        className={props.bubbleClassName}
        style={props.bubbleStyle}
      >
        {props.children}
      </Pressable>
      {pills.length === 0 ? null : (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={label(pills)}
          accessibilityHint={
            canReact
              ? gt`Opens reactions. Long press to see who reacted`
              : gt`Long press to see who reacted`
          }
          hitSlop={10}
          delayLongPress={350}
          onPress={canReact ? open : undefined}
          onLongPress={() => {
            void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
            setWhoOpen(true);
          }}
          className={cn(BADGE, "ml-3 self-start active:opacity-70")}
        >
          <BadgeEmoji pills={pills} />
        </Pressable>
      )}
      {element}
      {moreOpen ? (
        <BotReactionSheet
          chosen={chosen}
          onPick={(emoji) => {
            setMoreOpen(false);
            void pick(emoji);
          }}
          onClose={() => setMoreOpen(false)}
        />
      ) : null}
      {whoOpen && pills.length > 0 ? (
        <WhoReactedSheet
          entry={props.entry}
          pills={pills}
          canRemove={canReact}
          onRemove={(emoji) => void pick(emoji)}
          onClose={() => setWhoOpen(false)}
        />
      ) : null}
    </>
  );
}
