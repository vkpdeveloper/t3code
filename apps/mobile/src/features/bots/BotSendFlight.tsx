import * as Haptics from "../../lib/haptics";
import {
  createContext,
  type ReactNode,
  use,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  type LayoutChangeEvent,
  type ScrollViewInstance,
  type StyleProp,
  View,
  type ViewStyle,
} from "react-native";
import Animated, {
  type AnimatedRef,
  Easing,
  Extrapolation,
  FadeIn,
  interpolate,
  Keyframe,
  measure,
  ReduceMotion,
  runOnJS,
  useAnimatedRef,
  useAnimatedStyle,
  useScrollOffset,
  useSharedValue,
  withSpring,
} from "react-native-reanimated";

import { AppText as Text } from "../../components/ui/AppText";
import { resolveNativeMarkdownTypography } from "../../lib/appearancePreferences";
import { useReduceMotionEnabled } from "../../lib/appState";
import { SelectableMarkdownText } from "../../native/SelectableMarkdownText";
import { useAppearancePreferences } from "../settings/appearance/AppearancePreferencesProvider";
import {
  aimSendFlight,
  claimSendFlight,
  currentSendFlight,
  endSendFlight,
  type SendFlight,
  type SendFlightCorners,
  type SendFlightFeed,
  type SendFlightOrigin,
  type SendFlightTextBox,
  subscribeSendFlight,
} from "./BotSendFlight.logic";

// A sent message rises out of the composer into its place, growing to full size as it lands.
// Transform and opacity only, so the list measures the row once and stays at its end.
const sentMessageEntering = (durationMs: number) =>
  new Keyframe({
    0: { opacity: 0.4, transform: [{ translateY: 56 }, { scale: 0.96 }] },
    100: {
      opacity: 1,
      transform: [{ translateY: 0 }, { scale: 1 }],
      easing: Easing.bezier(0.32, 0.72, 0, 1),
    },
  })
    .duration(durationMs)
    .reduceMotion(ReduceMotion.System);
export const SENT_MESSAGE_ENTERING = sentMessageEntering(340);
/** How long a bot chat's sent message takes to land, rising or flying from the composer. */
export const BOT_SENT_MESSAGE_LANDS_MS = 220;
const BOT_SENT_MESSAGE_ENTERING = sentMessageEntering(BOT_SENT_MESSAGE_LANDS_MS);
// With Reduce Motion a bot chat's sent message still fades in rather than popping.
const SENT_MESSAGE_FADE = FadeIn.duration(150).reduceMotion(ReduceMotion.Never);

// Lands in about BOT_SENT_MESSAGE_LANDS_MS: slightly underdamped, clamped where it first arrives.
const FLIGHT_SPRING = { damping: 41, stiffness: 560, overshootClamping: true };
// A hidden row shows by then whatever happened to its flight, such as a recycled row.
const FLIGHT_RELEASE_MS = 700;
// About the first 90ms of the spring, in which the text takes on its bubble.
const BECOME_BUBBLE = 0.67;
// The user bubble's px-3.5 py-2.5.
const BUBBLE_PADDING_X = 14;
const BUBBLE_PADDING_Y = 10;
const BUBBLE_RADIUS = 20;

const FlightTargetContext = createContext<{
  readonly bubble: AnimatedRef<View>;
  readonly onLayout: (event: LayoutChangeEvent, corners: SendFlightCorners) => void;
  readonly onTextLayout: (event: LayoutChangeEvent) => void;
} | null>(null);

/** A bot chat's feed; its sent rows fly only inside one. */
export const SendFlightFeedContext = createContext<SendFlightFeed | null>(null);

/**
 * On Android, the list's native scroll for the flight to follow: `attach` goes on the list's
 * scroll view and `list` into the feed context. Null when not enabled.
 */
export function useSendFlightList(enabled: boolean) {
  const scroll = useAnimatedRef<ScrollViewInstance>();
  const content = useAnimatedRef<View>();
  const offset = useScrollOffset(enabled ? scroll : null);
  if (!enabled) return null;
  return {
    list: { scroll, content, offset },
    attach: (view: ScrollViewInstance | null) => {
      scroll(view);
      content(view?.getInnerViewRef() ?? null);
    },
  };
}

/**
 * A bot chat's sent message row. The row that comes from a send takes the composer's text and
 * stays hidden while the text flies into its bubble; any other fresh row rises in.
 */
export function BotSentMessageRow(props: {
  readonly enterAnimated: boolean;
  readonly className: string;
  readonly children: ReactNode;
}) {
  const reduceMotion = useReduceMotionEnabled();
  const feed = use(SendFlightFeedContext);
  const [origin] = useState(() =>
    props.enterAnimated && !reduceMotion && feed !== null ? claimSendFlight(Date.now()) : null,
  );
  if (origin !== null && feed !== null) {
    return (
      <FlyingSentMessageRow origin={origin} feed={feed} className={props.className}>
        {props.children}
      </FlyingSentMessageRow>
    );
  }
  return (
    <Animated.View
      className={props.className}
      {...(props.enterAnimated
        ? { entering: reduceMotion ? SENT_MESSAGE_FADE : BOT_SENT_MESSAGE_ENTERING }
        : {})}
    >
      {props.children}
    </Animated.View>
  );
}

function FlyingSentMessageRow(props: {
  readonly origin: SendFlightOrigin;
  readonly feed: SendFlightFeed;
  readonly className: string;
  readonly children: ReactNode;
}) {
  const { origin } = props;
  const ref = useAnimatedRef<View>();
  const bubble = useRef<{
    readonly width: number;
    readonly height: number;
    readonly corners: SendFlightCorners;
  } | null>(null);
  const text = useRef<SendFlightTextBox | null>(null);
  const progress = useSharedValue(0);
  const landed = useSharedValue(0);
  const launched = useRef(false);
  const rowStyle = useAnimatedStyle(() => ({ opacity: landed.get() }));
  const land = () => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    endSendFlight(origin);
  };
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a row hidden for its flight always shows: on a timer if the flight stalls, and the overlay lets go once the row leaves
  useEffect(() => {
    const release = setTimeout(() => {
      landed.set(1);
      endSendFlight(origin);
    }, FLIGHT_RELEASE_MS);
    return () => {
      clearTimeout(release);
      endSendFlight(origin);
    };
  }, [landed, origin]);
  // Flies once both the bubble and its text have a layout, in either order.
  const aim = () => {
    if (bubble.current === null || text.current === null) return;
    if (!launched.current) {
      launched.current = true;
      progress.set(
        withSpring(1, FLIGHT_SPRING, (finished) => {
          // Row in, overlay out, in the same frame.
          landed.set(1);
          if (finished) runOnJS(land)();
        }),
      );
    }
    aimSendFlight(origin, {
      ref,
      ...bubble.current,
      text: text.current,
      feed: props.feed,
      progress,
      landed,
    });
  };
  const onLayout = (event: LayoutChangeEvent, corners: SendFlightCorners) => {
    const { width, height } = event.nativeEvent.layout;
    bubble.current = { width, height, corners };
    aim();
  };
  const onTextLayout = (event: LayoutChangeEvent) => {
    const { x, y, width } = event.nativeEvent.layout;
    text.current = { x, y, width };
    aim();
  };
  return (
    <FlightTargetContext value={{ bubble: ref, onLayout, onTextLayout }}>
      <Animated.View className={props.className} style={rowStyle}>
        {props.children}
      </Animated.View>
    </FlightTargetContext>
  );
}

/** The sent bubble's frame; a flying row measures it as the flight's destination. */
export function BotSentBubbleTarget(props: {
  readonly style: StyleProp<ViewStyle>;
  readonly corners: SendFlightCorners;
  readonly children: ReactNode;
}) {
  const flight = use(FlightTargetContext);
  if (flight === null) return <View style={props.style}>{props.children}</View>;
  const { bubble, onLayout } = flight;
  const { corners } = props;
  return (
    <Animated.View
      ref={bubble}
      collapsable={false}
      onLayout={(event) => onLayout(event, corners)}
      style={props.style}
    >
      {props.children}
    </Animated.View>
  );
}

/** The sent bubble's text, inside its padding; a flying row lays its text out the same. */
export function BotSentBubbleText(props: { readonly children: ReactNode }) {
  const flight = use(FlightTargetContext);
  if (flight === null) return props.children;
  return <View onLayout={flight.onTextLayout}>{props.children}</View>;
}

/** Draws the text on its way from the composer to its bubble, above everything in a bot chat. */
export function BotSendFlightOverlay() {
  const flight = useSyncExternalStore(subscribeSendFlight, currentSendFlight);
  const root = useAnimatedRef<View>();
  const [rootFrame, setRootFrame] = useState<{ readonly x: number; readonly y: number } | null>(
    null,
  );
  return (
    <Animated.View
      ref={root}
      collapsable={false}
      pointerEvents="none"
      className="absolute inset-0"
      onLayout={() => root.current?.measureInWindow((x, y) => setRootFrame({ x, y }))}
    >
      {flight !== null && rootFrame !== null ? (
        <FlyingText key={flight.origin.at} flight={flight} root={root} rootFrame={rootFrame} />
      ) : null}
    </Animated.View>
  );
}

function FlyingText(props: {
  readonly flight: SendFlight;
  readonly root: AnimatedRef<View>;
  readonly rootFrame: { readonly x: number; readonly y: number };
}) {
  const { origin, target } = props.flight;
  const { root } = props;
  const { appearance, fontFamilies } = useAppearancePreferences();
  const typography = resolveNativeMarkdownTypography(appearance.baseFontSize);
  const idle = useSharedValue(0);
  const measuredHeight = useSharedValue(0);
  const progress = target?.progress ?? idle;
  const landed = target?.landed ?? idle;
  const targetRef = target?.ref ?? null;
  const list = target?.feed.list ?? null;
  const targetHeight = target?.height ?? 0;
  const inset = target?.text ?? { x: BUBBLE_PADDING_X, y: BUBBLE_PADDING_Y };
  // Both measured in window points the same way as the composer, so status bar offsets cancel.
  const startX = origin.x - props.rootFrame.x - inset.x;
  const startCenterY = origin.centerY - props.rootFrame.y;
  const boxStyle = useAnimatedStyle(() => {
    const boxHeight = targetHeight > 0 ? targetHeight : measuredHeight.get();
    if (boxHeight === 0) return { opacity: 0 };
    const startY = startCenterY - boxHeight / 2;
    const p = progress.get();
    if (targetRef === null || p === 0) {
      return { opacity: 1, transform: [{ translateX: startX }, { translateY: startY }] };
    }
    // The list can scroll under the flight, so the bubble is measured again every frame.
    const to = measure(targetRef);
    const from = measure(root);
    // A bubble that cannot be measured has left the list; its row shows on its own.
    if (to === null || from === null) return { opacity: 0 };
    let toY = to.pageY;
    if (list !== null) {
      // Swap the scroll position React last committed for the native one.
      const scroll = measure(list.scroll);
      const content = measure(list.content);
      if (scroll !== null && content !== null) {
        toY += scroll.pageY - content.pageY - list.offset.get();
      }
    }
    return {
      opacity: 1 - landed.get(),
      transform: [
        { translateX: startX + (to.pageX - from.pageX - startX) * p },
        { translateY: startY + (toY - from.pageY - startY) * p },
      ],
    };
  });
  // The bubble and its text color fade in together; the composer's text color fades out.
  const bubbleStyle = useAnimatedStyle(() => ({
    opacity: interpolate(progress.get(), [0, BECOME_BUBBLE], [0, 1], Extrapolation.CLAMP),
  }));
  const composerTextStyle = useAnimatedStyle(() => ({
    opacity: interpolate(progress.get(), [0, BECOME_BUBBLE], [1, 0], Extrapolation.CLAMP),
  }));
  // The native text draws a frame or more after it mounts, off the main thread on Android.
  const [composerDrawn, setComposerDrawn] = useState(false);
  const [bubbleDrawn, setBubbleDrawn] = useState(false);
  const drawn = composerDrawn && bubbleDrawn;
  const composerText = (
    <Text
      className="text-foreground"
      style={{
        fontSize: typography.fontSize,
        lineHeight: typography.lineHeight,
        fontFamily: fontFamilies.regular,
      }}
    >
      {origin.text}
    </Text>
  );
  const radii = {
    borderRadius: BUBBLE_RADIUS,
    borderTopRightRadius: target?.corners.topRight ?? BUBBLE_RADIUS,
    borderBottomRightRadius: target?.corners.bottomRight ?? BUBBLE_RADIUS,
  };
  const background = (
    <Animated.View
      className="absolute inset-0 bg-bot-chat-user-bubble"
      style={[radii, bubbleStyle]}
    />
  );
  // One box for the whole flight: a view mounted mid-flight would show the style's first value.
  return (
    <Animated.View
      style={[
        {
          position: "absolute",
          left: 0,
          top: 0,
          width: target?.width ?? origin.width + BUBBLE_PADDING_X * 2,
          ...(target ? { height: target.height } : {}),
        },
        boxStyle,
      ]}
    >
      {background}
      {target === null ? (
        // Until its bubble lays out, the text holds its place in the composer.
        <View
          onLayout={(event) => measuredHeight.set(event.nativeEvent.layout.height)}
          style={{ paddingHorizontal: BUBBLE_PADDING_X, paddingVertical: BUBBLE_PADDING_Y }}
        >
          {composerText}
        </View>
      ) : (
        // The bubble's own text view at its text's width and place, so it wraps and lands the same.
        <>
          <Animated.View style={[textBox(target.text), composerTextStyle]}>
            {/* The composer's text stays until both native texts have drawn, then they swap at once. */}
            {drawn ? null : (
              <View style={{ position: "absolute", left: 0, top: 0, width: origin.width }}>
                {composerText}
              </View>
            )}
            <View style={drawn ? undefined : { opacity: 0 }}>
              <SelectableMarkdownText
                markdown={origin.text}
                userMessage
                selectable={false}
                preserveSoftBreaks
                textStyle={{ ...target.feed.textStyle, color: target.feed.composerTextColor }}
                onRenderedTextChange={() => setComposerDrawn(true)}
              />
            </View>
          </Animated.View>
          <Animated.View style={[textBox(target.text), bubbleStyle]}>
            <View style={drawn ? undefined : { opacity: 0 }}>
              <SelectableMarkdownText
                markdown={origin.text}
                userMessage
                selectable={false}
                preserveSoftBreaks
                textStyle={target.feed.textStyle}
                onRenderedTextChange={() => setBubbleDrawn(true)}
              />
            </View>
          </Animated.View>
        </>
      )}
    </Animated.View>
  );
}

function textBox(text: SendFlightTextBox) {
  return { position: "absolute", left: text.x, top: text.y, width: text.width } as const;
}
