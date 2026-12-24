import { BOT_REACTION_QUICK_EMOJIS } from "@t3tools/client-runtime/state/bot-message-reactions";
import * as Haptics from "../../lib/haptics";
import { useGT } from "gt-react-native";
import { use, useEffect, useRef, useState, type ReactNode } from "react";
import {
  type LayoutRectangle,
  Pressable,
  ScrollView,
  Share,
  type StyleProp,
  View,
  type ViewInstance,
  type ViewStyle,
} from "react-native";
import { useKeyboardState } from "react-native-keyboard-controller";
import Animated, {
  Easing,
  FadeIn,
  FadeOut,
  ReduceMotion,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { type AppSymbolName, SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { BackdropBlur } from "../../components/ui/BackdropBlur";
import { OverlayPortal } from "../../components/ui/OverlayPortal";
import { SelectableTextBlock } from "../../components/ui/SelectableTextBlock";
import { Sheet } from "../../components/ui/Sheet";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useHardwareBack } from "../../lib/backHandler";
import { cn } from "../../lib/cn";
import { tryCopyTextWithHaptic } from "../../lib/copyTextWithHaptic";
import { SelectableMarkdownText } from "../../native/SelectableMarkdownText";
import type { NativeMarkdownTextStyle } from "../../native/SelectableMarkdownText.types";
import { formatBotDate } from "../bots/botTime";
import { HoldSwipeContext } from "./SwipeToReply";

const SCREEN_MARGIN = 12;
const GAP = 8;
const MENU_WIDTH = 220;
const MIN_PREVIEW_HEIGHT = 44;

// One-shot on open; the pressed message rises a little out of the blur and its actions grow from
// under it. Everything fades together on close.
const BACKDROP_ENTERING = FadeIn.duration(160).reduceMotion(ReduceMotion.System);
const OVERLAY_EXITING = FadeOut.duration(120).reduceMotion(ReduceMotion.System);
const LIFT_TIMING = {
  duration: 200,
  easing: Easing.out(Easing.cubic),
  reduceMotion: ReduceMotion.System,
};
const CARD_TIMING = { ...LIFT_TIMING, duration: 180 };
const CARD_ORIGIN = { transformOrigin: "top" } as const;

export type MessageMenuOptions = {
  /** What Copy writes: the message as sent. */
  readonly text: string;
  /** The message as read: shown lifted, shared, and offered to select from. Built on open. */
  readonly plainText: () => string;
  readonly tone: "assistant" | "user";
  /** The bubble's own text style, so the lifted message wraps as its bubble does. */
  readonly textStyle: NativeMarkdownTextStyle;
  readonly onReply?: () => void;
  /** When it was sent, shown in full over the actions. */
  readonly sentAt?: string;
  readonly onRemember?: () => void;
  readonly onMakeRoutine?: () => void;
  /** A message its machine does not have yet: Copy, and these unless it is on its way. */
  readonly unsent?: {
    readonly onEdit?: (() => void) | undefined;
    readonly onDelete?: (() => void) | undefined;
  };
  /** A bot's quick emoji, in a bar above the lifted message. */
  readonly reactions?: {
    readonly chosen: ReadonlySet<string>;
    readonly onPick: (emoji: string) => void;
    readonly onMore: () => void;
  };
};

/**
 * A messenger's long-press menu: the app blurs, the message lifts out of it, a bot's emoji sit
 * over it and its actions under it. Pass `attach` as the bubble's ref, call `open` on long press,
 * and render `element`.
 */
export function useMessageMenu(options: MessageMenuOptions) {
  // State, not a ref: the compiler bails out of a component that might read a ref in render.
  const [bubble, setBubble] = useState<ViewInstance | null>(null);
  const [opened, setOpened] = useState<{
    readonly anchor: LayoutRectangle;
    readonly plainText: string;
  } | null>(null);
  const [selecting, setSelecting] = useState<string | null>(null);
  const holdSwipe = use(HoldSwipeContext);
  const open = () => {
    if (holdSwipe !== null && !holdSwipe()) return;
    bubble?.measureInWindow((x, y, width, height) => {
      void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
      setOpened({ anchor: { x, y, width, height }, plainText: options.plainText() });
    });
  };
  const close = () => setOpened(null);
  const element = (
    <>
      {opened === null ? null : (
        <MessageMenuOverlay
          anchor={opened.anchor}
          plainText={opened.plainText}
          options={options}
          onClose={close}
          onSelectText={() => {
            close();
            setSelecting(opened.plainText);
          }}
        />
      )}
      {selecting === null ? null : (
        <MessageTextSheet text={selecting} onClose={() => setSelecting(null)} />
      )}
    </>
  );
  return { attach: setBubble, open, element };
}

/** A bubble whose long press opens the message menu. */
export function MessageMenuPressable(props: {
  readonly menu: MessageMenuOptions;
  readonly className?: string;
  readonly style?: StyleProp<ViewStyle>;
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const { attach, open, element } = useMessageMenu(props.menu);
  return (
    <>
      <Pressable
        ref={attach}
        collapsable={false}
        accessibilityHint={gt`Long press for more options`}
        delayLongPress={350}
        onLongPress={open}
        className={props.className}
        style={props.style}
      >
        {props.children}
      </Pressable>
      {element}
    </>
  );
}

type Size = { readonly width: number; readonly height: number };

// Only the size: keeping the position would re-render each time placing them moves them.
const sizeOf = ({ width, height }: LayoutRectangle): Size => ({ width, height });

type MenuAction = {
  readonly key: string;
  readonly label: string;
  readonly icon: AppSymbolName;
  readonly destructive?: boolean;
  readonly onPress: () => void;
};

function MessageMenuOverlay(props: {
  readonly anchor: LayoutRectangle;
  readonly plainText: string;
  readonly options: MessageMenuOptions;
  readonly onClose: () => void;
  readonly onSelectText: () => void;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  // The overlay spans the whole window, keyboard included, so it keeps clear of an open keyboard.
  const keyboard = useKeyboardState((state) => (state.isVisible ? state.height : 0));
  const overlayRef = useRef<ViewInstance>(null);
  const [frame, setFrame] = useState<LayoutRectangle | null>(null);
  const [header, setHeader] = useState<Size | null>(null);
  const [preview, setPreview] = useState<Size | null>(null);
  const [menu, setMenu] = useState<Size | null>(null);
  useHardwareBack(true, () => {
    props.onClose();
    return true;
  });
  const locale = useFormattingLocale();
  const { options, onClose } = props;
  const run = (action: () => void) => () => {
    onClose();
    action();
  };
  const { onReply, onRemember, onMakeRoutine } = options;
  const copy: MenuAction = {
    key: "copy",
    label: gt`Copy`,
    icon: "doc.on.doc",
    onPress: run(() => void tryCopyTextWithHaptic(options.text)),
  };
  const unsentActions = ({
    onEdit,
    onDelete,
  }: NonNullable<MessageMenuOptions["unsent"]>): MenuAction[] => [
    copy,
    ...(onEdit
      ? [{ key: "edit", label: gt`Edit`, icon: "pencil" as const, onPress: run(onEdit) }]
      : []),
    ...(onDelete
      ? [
          {
            key: "delete",
            label: gt`Delete`,
            icon: "trash" as const,
            destructive: true,
            onPress: run(onDelete),
          },
        ]
      : []),
  ];
  const sentActions = (): MenuAction[] => [
    ...(onReply
      ? [
          {
            key: "reply",
            label: gt({ context: "verb, answers a chat message" })`Reply`,
            icon: "arrow.uturn.backward" as const,
            onPress: run(onReply),
          },
        ]
      : []),
    copy,
    {
      key: "select",
      label: gt`Select text`,
      icon: "text.alignleft",
      onPress: props.onSelectText,
    },
    {
      key: "share",
      label: gt({ context: "verb, opens the share sheet" })`Share`,
      icon: "square.and.arrow.up",
      onPress: run(() => void Share.share({ message: props.plainText }).catch(() => undefined)),
    },
    ...(onRemember
      ? [
          {
            key: "remember",
            label: gt`Remember this`,
            icon: "brain" as const,
            onPress: run(onRemember),
          },
        ]
      : []),
    ...(onMakeRoutine
      ? [
          {
            key: "routine",
            label: gt`Make it a routine`,
            icon: "calendar.badge.clock" as const,
            onPress: run(onMakeRoutine),
          },
        ]
      : []),
  ];
  const actions = options.unsent ? unsentActions(options.unsent) : sentActions();
  const { reactions } = options;
  const hasHeader = reactions !== undefined;

  const place = (() => {
    if (frame === null || menu === null || (hasHeader && header === null)) return null;
    const minTop = insets.top + SCREEN_MARGIN;
    const maxBottom = frame.height - Math.max(insets.bottom, keyboard) - SCREEN_MARGIN;
    const headerBlock = header === null || !hasHeader ? 0 : header.height + GAP;
    const menuBlock = GAP + menu.height;
    const maxPreview = Math.max(MIN_PREVIEW_HEIGHT, maxBottom - minTop - headerBlock - menuBlock);
    if (preview === null) return { maxPreview, top: null };
    const total = headerBlock + preview.height + menuBlock;
    const top = Math.max(
      minTop,
      Math.min(props.anchor.y - frame.y - headerBlock, maxBottom - total),
    );
    const bubbleLeft = props.anchor.x - frame.x;
    // Each sits on the message's own side, or pins to the screen's edge.
    const align = (width: number) =>
      Math.max(
        SCREEN_MARGIN,
        Math.min(
          options.tone === "user" ? bubbleLeft + props.anchor.width - width : bubbleLeft,
          frame.width - width - SCREEN_MARGIN,
        ),
      );
    return {
      maxPreview,
      top,
      header: { top, left: align(header?.width ?? 0) },
      preview: { top: top + headerBlock, left: bubbleLeft },
      menu: { top: top + headerBlock + preview.height + GAP, left: align(menu.width) },
    };
  })();
  const placed = place?.top != null;
  const hidden = placed ? undefined : "opacity-0";
  const lift = useSharedValue(0);
  const card = useSharedValue(0);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- starts the lift once the message and its actions are measured and shown; until then they sit hidden
  useEffect(() => {
    if (!placed) return;
    lift.set(withTiming(1, LIFT_TIMING));
    card.set(withTiming(1, CARD_TIMING));
  }, [placed, lift, card]);
  const liftStyle = useAnimatedStyle(() => ({ transform: [{ scale: 0.96 + 0.04 * lift.get() }] }));
  const cardStyle = useAnimatedStyle(() => ({
    opacity: card.get(),
    transform: [{ scale: 0.92 + 0.08 * card.get() }],
  }));

  return (
    <OverlayPortal>
      <Animated.View
        entering={BACKDROP_ENTERING}
        exiting={OVERLAY_EXITING}
        className="absolute inset-0"
      >
        <BackdropBlur />
        <Pressable
          ref={overlayRef}
          accessibilityRole="button"
          accessibilityLabel={gt`Close`}
          onLayout={() =>
            overlayRef.current?.measureInWindow((x, y, width, height) =>
              setFrame({ x, y, width, height }),
            )
          }
          onPress={onClose}
          className="absolute inset-0"
        />
      </Animated.View>
      {reactions ? (
        <Animated.View
          exiting={OVERLAY_EXITING}
          onLayout={(event) => setHeader(sizeOf(event.nativeEvent.layout))}
          style={place?.top == null ? undefined : place.header}
          className={cn("absolute", hidden)}
        >
          <QuickReactions
            chosen={reactions.chosen}
            onPick={(emoji) => run(() => reactions.onPick(emoji))()}
            onMore={run(reactions.onMore)}
          />
        </Animated.View>
      ) : null}
      <Animated.View
        exiting={OVERLAY_EXITING}
        pointerEvents="none"
        onLayout={(event) => setPreview(sizeOf(event.nativeEvent.layout))}
        style={[
          { width: props.anchor.width, maxHeight: place?.maxPreview },
          place?.top == null ? undefined : place.preview,
          liftStyle,
        ]}
        className={cn(
          "absolute overflow-hidden rounded-[20px] px-3.5 py-2.5 shadow-lg shadow-black/25",
          options.tone === "user" ? "bg-bot-chat-user-bubble" : "bg-bot-bubble",
          hidden,
        )}
      >
        <SelectableMarkdownText
          // Every ASCII punctuation mark escaped, so the plain text shows as written.
          markdown={props.plainText.replace(/[!-/:-@[-`{-~]/g, "\\$&")}
          userMessage={options.tone === "user"}
          selectable={false}
          preserveSoftBreaks
          textStyle={options.textStyle}
        />
      </Animated.View>
      <Animated.View
        accessibilityRole="menu"
        exiting={OVERLAY_EXITING}
        onLayout={(event) => setMenu(sizeOf(event.nativeEvent.layout))}
        style={[
          CARD_ORIGIN,
          { width: MENU_WIDTH },
          place?.top == null ? undefined : place.menu,
          cardStyle,
        ]}
        className="absolute overflow-hidden rounded-2xl bg-grouped-card py-1 shadow-lg shadow-black/25"
      >
        {options.sentAt === undefined ? null : (
          <Text className="px-4 pt-2 pb-1 text-xs text-foreground-muted">
            {formatBotDate("exact", locale, new Date(options.sentAt))}
          </Text>
        )}
        {actions.map((action) => (
          <Pressable
            key={action.key}
            accessibilityRole="menuitem"
            onPress={action.onPress}
            className="min-h-11 flex-row items-center justify-between gap-3 px-4 active:bg-subtle"
          >
            <Text className={cn("text-base", action.destructive && "text-danger-foreground")}>
              {action.label}
            </Text>
            <SymbolView
              name={action.icon}
              size={17}
              tintColorClassName={
                action.destructive ? "accent-danger-foreground" : "accent-icon-muted"
              }
            />
          </Pressable>
        ))}
      </Animated.View>
    </OverlayPortal>
  );
}

/** The quick emoji, with more behind the plus. */
function QuickReactions(props: {
  readonly chosen: ReadonlySet<string>;
  readonly onPick: (emoji: string) => void;
  readonly onMore: () => void;
}) {
  const gt = useGT();
  return (
    <View
      accessibilityRole="menu"
      accessibilityLabel={gt`Reactions`}
      className="flex-row items-center gap-0.5 rounded-full bg-grouped-card p-1 shadow-lg shadow-black/25"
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
  );
}

/** The whole message, to select part of it. */
function MessageTextSheet(props: { readonly text: string; readonly onClose: () => void }) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  return (
    <Sheet title={gt`Select text`} onClose={props.onClose}>
      <ScrollView
        contentInsetAdjustmentBehavior="automatic"
        contentContainerClassName="px-5 pt-2"
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
      >
        <SelectableTextBlock text={props.text} />
      </ScrollView>
    </Sheet>
  );
}
