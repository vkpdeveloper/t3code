import { useAtomValue } from "@effect/atom-react";
import {
  BOT_REACTION_MORE_EMOJIS,
  BOT_REACTION_QUICK_EMOJIS,
  type BotMessageReactionPill,
  type BotMessageReactionTarget,
  createBotMessageReactionAtoms,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import type { EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts";
import * as Haptics from "expo-haptics";
import { useGT, useMessages } from "gt-react-native";
import { useState, type ReactElement } from "react";
import { Pressable, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Menu } from "../../components/ui/Menu";
import { Sheet } from "../../components/ui/Sheet";
import { cn } from "../../lib/cn";
import { tryCopyTextWithHaptic } from "../../lib/copyTextWithHaptic";
import { type EnvironmentBot, useBotForThread } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);
const PILL = "min-h-7 flex-row items-center gap-1 rounded-full border px-2 active:opacity-70";
const MORE_ACTION = "more";
const COPY_ACTION = "copy";

/**
 * Emoji under a message in a bot's own chat, and optionally a button to add one; a bot reply's
 * long press adds one too (`BotReplyActions`). Renders nothing in any other thread.
 */
export function BotMessageReactions(props: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
  /** Shows the add button. */
  readonly canAdd?: boolean;
}) {
  const entry = useBotForThread({ environmentId: props.environmentId, threadId: props.threadId });
  if (entry === null) return null;
  return <BotMessageReactionsRow {...props} entry={entry} canAdd={props.canAdd ?? true} />;
}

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

/**
 * Reactions on the user's own message in a bot's chat, as a tapback: just the emoji, on the
 * bubble's bottom corner, with who reacted in its label. Place it inside the bubble. Renders
 * nothing in any other thread.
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
  const who = useReactionAuthor(props.entry);
  const pills = useAtomValue(
    reactionAtoms.messageReactionsAtom({
      environmentId: props.environmentId,
      threadId: props.threadId,
      messageId: props.messageId,
    }),
  );
  if (pills.length === 0) return null;
  const label = pills
    .map((pill) => gt`${{ name: who(pill) }} reacted ${{ emoji: pill.emoji }}`)
    .join(", ");
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={label}
      className="absolute -bottom-3 -left-2 h-6 flex-row items-center gap-0.5 rounded-full border border-border-subtle bg-grouped-card px-1.5"
    >
      {pills.map((pill) => (
        <Text key={pill.emoji} className="text-sm">
          {pill.emoji}
        </Text>
      ))}
    </View>
  );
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
  const react = async (emoji: string, on: boolean) => {
    void Haptics.selectionAsync();
    const result = await reactToMessage({
      environmentId: target.environmentId,
      input: {
        botId: entry.bot.id,
        threadId: target.threadId,
        messageId: target.messageId,
        emoji,
        on,
      },
    });
    alertBotFailure(gt`Could not react`, result, m);
  };
  const pick = (emoji: string) => {
    const existing = pills.find((pill) => pill.emoji === emoji);
    void react(emoji, existing?.byUser !== true);
  };
  return { pills, canReact, react, pick };
}

function BotMessageReactionsRow(props: {
  readonly entry: EnvironmentBot;
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
  readonly canAdd: boolean;
}) {
  const gt = useGT();
  const { pills, canReact, react, pick } = useReactToBotMessage(props.entry, props);
  const who = useReactionAuthor(props.entry);
  const [moreOpen, setMoreOpen] = useState(false);
  const showAdd = props.canAdd && canReact;
  if (pills.length === 0 && !showAdd) return null;
  return (
    <View className="mt-1 flex-row flex-wrap items-center justify-start gap-1.5">
      {pills.map((pill) => (
        <Pressable
          key={pill.emoji}
          accessibilityRole="button"
          accessibilityLabel={`${pill.emoji} ${who(pill)}`}
          accessibilityState={{ selected: pill.byUser, disabled: !canReact }}
          disabled={!canReact}
          hitSlop={8}
          onPress={() => void react(pill.emoji, !pill.byUser)}
          className={cn(
            PILL,
            pill.byUser ? "border-primary bg-primary/10" : "border-border-subtle bg-grouped-card",
          )}
        >
          <Text className="text-sm">{pill.emoji}</Text>
          <Text numberOfLines={1} className="max-w-28 text-xs font-t3-medium text-foreground-muted">
            {who(pill)}
          </Text>
        </Pressable>
      ))}
      {showAdd ? (
        <Menu
          accessibilityLabel={gt`Add reaction`}
          actions={[
            ...BOT_REACTION_QUICK_EMOJIS.map((emoji) => ({ id: emoji, title: emoji })),
            { id: MORE_ACTION, title: gt`More` },
          ]}
          onPressAction={({ nativeEvent }) => {
            if (nativeEvent.event === MORE_ACTION) setMoreOpen(true);
            else pick(nativeEvent.event);
          }}
        >
          <View className={cn(PILL, "border-border-subtle")}>
            <SymbolView name="face.smiling" size={14} tintColorClassName="accent-icon-muted" />
          </View>
        </Menu>
      ) : null}
      {moreOpen ? (
        <BotReactionSheet
          onPick={(emoji) => {
            setMoreOpen(false);
            pick(emoji);
          }}
          onClose={() => setMoreOpen(false)}
        />
      ) : null}
    </View>
  );
}

/** Every emoji the picker offers, in a grid. */
export function BotReactionSheet(props: {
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
            onPress={() => props.onPick(emoji)}
            className="size-12 items-center justify-center rounded-xl active:bg-subtle-strong"
          >
            <Text className="text-2xl">{emoji}</Text>
          </Pressable>
        ))}
      </ScrollView>
    </Sheet>
  );
}

/**
 * A bot reply's long-press menu: the quick reactions, more, and Copy. Outside a bot's own chat,
 * or without leave to react, only Copy.
 */
export function BotReplyActions(props: {
  readonly target: BotMessageReactionTarget;
  readonly text: string;
  readonly children: ReactElement;
}) {
  const entry = useBotForThread({
    environmentId: props.target.environmentId,
    threadId: props.target.threadId,
  });
  return entry === null ? (
    <BotReplyMenu text={props.text} pick={null}>
      {props.children}
    </BotReplyMenu>
  ) : (
    <BotReplyReactMenu entry={entry} {...props} />
  );
}

function BotReplyReactMenu(props: {
  readonly entry: EnvironmentBot;
  readonly target: BotMessageReactionTarget;
  readonly text: string;
  readonly children: ReactElement;
}) {
  const { canReact, pick } = useReactToBotMessage(props.entry, props.target);
  return (
    <BotReplyMenu text={props.text} pick={canReact ? pick : null}>
      {props.children}
    </BotReplyMenu>
  );
}

function BotReplyMenu(props: {
  readonly text: string;
  readonly pick: ((emoji: string) => void) | null;
  readonly children: ReactElement;
}) {
  const gt = useGT();
  const [moreOpen, setMoreOpen] = useState(false);
  const { pick } = props;
  return (
    <>
      <Menu
        accessibilityLabel={gt`Message actions`}
        shouldOpenOnLongPress
        actions={[
          ...(pick === null
            ? []
            : [
                ...BOT_REACTION_QUICK_EMOJIS.map((emoji) => ({ id: emoji, title: emoji })),
                { id: MORE_ACTION, title: gt`More reactions` },
              ]),
          { id: COPY_ACTION, title: gt`Copy`, image: "doc.on.doc" },
        ]}
        onPressAction={({ nativeEvent }) => {
          if (nativeEvent.event === COPY_ACTION) void tryCopyTextWithHaptic(props.text);
          else if (nativeEvent.event === MORE_ACTION) setMoreOpen(true);
          else pick?.(nativeEvent.event);
        }}
      >
        {props.children}
      </Menu>
      {moreOpen && pick !== null ? (
        <BotReactionSheet
          onPick={(emoji) => {
            setMoreOpen(false);
            pick(emoji);
          }}
          onClose={() => setMoreOpen(false)}
        />
      ) : null}
    </>
  );
}
