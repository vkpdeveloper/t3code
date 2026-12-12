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
import { useRef, useState, type ReactNode } from "react";
import {
  type LayoutRectangle,
  Pressable,
  ScrollView,
  type StyleProp,
  View,
  type ViewInstance,
  type ViewStyle,
} from "react-native";
import { useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { OverlayPortal } from "../../components/ui/OverlayPortal";
import { Sheet } from "../../components/ui/Sheet";
import { useHardwareBack } from "../../lib/backHandler";
import { cn } from "../../lib/cn";
import { tryCopyTextWithHaptic } from "../../lib/copyTextWithHaptic";
import { type EnvironmentBot, useBotForThread } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);
const SCREEN_MARGIN = 12;
const BUBBLE_GAP = 8;
// The badge's ring takes the screen's color so it reads as cut out of the bubble's edge.
const BADGE =
  "h-7 flex-row items-center gap-0.5 rounded-full border-2 border-screen bg-subtle px-1.5";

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
 * corner, with who reacted in its label and a long press. Place it inside the bubble. Renders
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
        hitSlop={6}
        onLongPress={() => {
          void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
          setWhoOpen(true);
        }}
        className={cn(BADGE, "absolute -bottom-3.5 -left-2")}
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
 * A bot reply's bubble with its reactions, as in a messenger: a long press raises a bar of emoji
 * above it and Copy below, and its reactions sit on its bottom corner. Outside a bot's own chat,
 * or without leave to react, a long press copies.
 */
export function BotReplyReactable(props: {
  readonly target: BotMessageReactionTarget;
  readonly text: string;
  readonly hint: string;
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
      <Pressable
        accessibilityHint={props.hint}
        delayLongPress={350}
        onLongPress={() => void tryCopyTextWithHaptic(props.text)}
        className={props.bubbleClassName}
        style={props.bubbleStyle}
      >
        {props.children}
      </Pressable>
    );
  }
  return <BotReplyReactableFor {...props} entry={entry} />;
}

function BotReplyReactableFor(props: {
  readonly entry: EnvironmentBot;
  readonly target: BotMessageReactionTarget;
  readonly text: string;
  readonly hint: string;
  readonly bubbleClassName: string;
  readonly bubbleStyle: StyleProp<ViewStyle>;
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const label = useReactionLabel(props.entry);
  const { pills, canReact, pick } = useReactToBotMessage(props.entry, props.target);
  // State, not a ref: the compiler bails out of a component that might read a ref in render.
  const [bubble, setBubble] = useState<ViewInstance | null>(null);
  const [anchor, setAnchor] = useState<LayoutRectangle | null>(null);
  const [moreOpen, setMoreOpen] = useState(false);
  const [whoOpen, setWhoOpen] = useState(false);
  const chosen = new Set(pills.filter((pill) => pill.byUser).map((pill) => pill.emoji));
  const open = () => {
    bubble?.measureInWindow((x, y, width, height) => {
      void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
      setAnchor({ x, y, width, height });
    });
  };
  const onLongPress = canReact ? open : () => void tryCopyTextWithHaptic(props.text);

  return (
    <>
      <Pressable
        ref={setBubble}
        collapsable={false}
        accessibilityHint={canReact ? gt`Long press for reactions and copy` : props.hint}
        delayLongPress={350}
        onLongPress={onLongPress}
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
          hitSlop={6}
          delayLongPress={350}
          onPress={canReact ? open : undefined}
          onLongPress={() => {
            void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
            setWhoOpen(true);
          }}
          // Overlaps the bubble's bottom edge, and still takes room so the next row clears it.
          className={cn(BADGE, "-mt-2.5 ml-3 self-start active:opacity-70")}
        >
          <BadgeEmoji pills={pills} />
        </Pressable>
      )}
      {anchor === null ? null : (
        <ReactionBar
          anchor={anchor}
          chosen={chosen}
          onPick={(emoji) => {
            setAnchor(null);
            void pick(emoji);
          }}
          onMore={() => {
            setAnchor(null);
            setMoreOpen(true);
          }}
          onCopy={() => {
            setAnchor(null);
            void tryCopyTextWithHaptic(props.text);
          }}
          onClose={() => setAnchor(null)}
        />
      )}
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

type Size = { readonly width: number; readonly height: number };

// Only the size: keeping the position would re-render each time placing them moves them.
const sizeOf = ({ width, height }: LayoutRectangle): Size => ({ width, height });

/**
 * The quick emoji in a floating bar over the message, with more behind the plus, and Copy under
 * it. Each goes on the side of the message with room, or pins to the screen's edge when the
 * message fills it.
 */
function ReactionBar(props: {
  readonly anchor: LayoutRectangle;
  readonly chosen: ReadonlySet<string>;
  readonly onPick: (emoji: string) => void;
  readonly onMore: () => void;
  readonly onCopy: () => void;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  // The overlay spans the whole window, keyboard included, so it keeps clear of an open keyboard.
  const keyboard = useKeyboardState((state) => (state.isVisible ? state.height : 0));
  const [overlay, setOverlay] = useState<LayoutRectangle | null>(null);
  const overlayRef = useRef<ViewInstance>(null);
  const [bar, setBar] = useState<Size | null>(null);
  const [copy, setCopy] = useState<Size | null>(null);
  useHardwareBack(true, () => {
    props.onClose();
    return true;
  });

  const place = (() => {
    if (overlay === null || bar === null || copy === null) return null;
    const top = props.anchor.y - overlay.y;
    const bottom = top + props.anchor.height;
    const minTop = insets.top + SCREEN_MARGIN;
    const maxBottom = overlay.height - Math.max(insets.bottom, keyboard) - SCREEN_MARGIN;
    const left = (width: number) =>
      Math.max(
        SCREEN_MARGIN,
        Math.min(props.anchor.x - overlay.x, overlay.width - width - SCREEN_MARGIN),
      );
    const clampTop = (y: number, height: number) =>
      Math.max(minTop, Math.min(y, maxBottom - height));
    const barAbove = top - BUBBLE_GAP - bar.height;
    if (barAbove >= minTop) {
      return {
        bar: { top: barAbove, left: left(bar.width) },
        copy: { top: clampTop(bottom + BUBBLE_GAP, copy.height), left: left(copy.width) },
      };
    }
    // No room above: both go under the message, or over its bottom when it fills the screen.
    const barTop = clampTop(bottom + BUBBLE_GAP, bar.height + BUBBLE_GAP + copy.height);
    return {
      bar: { top: barTop, left: left(bar.width) },
      copy: { top: barTop + bar.height + BUBBLE_GAP, left: left(copy.width) },
    };
  })();
  const hidden = place === null ? "opacity-0" : undefined;

  return (
    <OverlayPortal>
      <Pressable
        ref={overlayRef}
        accessibilityRole="button"
        accessibilityLabel={gt`Close`}
        onLayout={() =>
          overlayRef.current?.measureInWindow((x, y, width, height) =>
            setOverlay({ x, y, width, height }),
          )
        }
        onPress={props.onClose}
        className="absolute inset-0 bg-black/20"
      />
      <View
        accessibilityRole="menu"
        accessibilityLabel={gt`Reactions`}
        onLayout={(event) => setBar(sizeOf(event.nativeEvent.layout))}
        style={place === null ? undefined : place.bar}
        className={cn(
          "absolute flex-row items-center gap-0.5 rounded-full border border-subtle bg-grouped-card p-1 shadow-lg shadow-black/20",
          hidden,
        )}
      >
        {BOT_REACTION_QUICK_EMOJIS.map((emoji) => (
          <Pressable
            key={emoji}
            accessibilityRole="menuitem"
            accessibilityLabel={emoji}
            accessibilityState={{ selected: props.chosen.has(emoji) }}
            onPress={() => props.onPick(emoji)}
            className={cn(
              "size-10 items-center justify-center rounded-full active:bg-subtle-strong",
              props.chosen.has(emoji) && "bg-subtle-strong",
            )}
          >
            <Text className="text-2xl">{emoji}</Text>
          </Pressable>
        ))}
        <Pressable
          accessibilityRole="menuitem"
          accessibilityLabel={gt`More reactions`}
          onPress={props.onMore}
          className="ml-0.5 size-9 items-center justify-center rounded-full bg-subtle active:bg-subtle-strong"
        >
          <SymbolView name="plus" size={18} tintColorClassName="accent-icon-muted" />
        </Pressable>
      </View>
      <Pressable
        accessibilityRole="menuitem"
        onLayout={(event) => setCopy(sizeOf(event.nativeEvent.layout))}
        onPress={props.onCopy}
        style={place === null ? undefined : place.copy}
        className={cn(
          "absolute flex-row items-center gap-2 rounded-full border border-subtle bg-grouped-card px-4 py-2.5 shadow-lg shadow-black/20 active:bg-subtle",
          hidden,
        )}
      >
        <SymbolView name="doc.on.doc" size={16} tintColorClassName="accent-icon-muted" />
        <Text className="text-sm font-t3-medium">{gt`Copy`}</Text>
      </Pressable>
    </OverlayPortal>
  );
}
