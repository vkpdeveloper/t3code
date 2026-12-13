import * as Haptics from "expo-haptics";
import {
  createContext,
  type ReactNode,
  use,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { type LayoutChangeEvent, type StyleProp, View, type ViewStyle } from "react-native";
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
  useSharedValue,
  withSpring,
} from "react-native-reanimated";

import { AppText as Text } from "../../components/ui/AppText";
import { resolveNativeMarkdownTypography } from "../../lib/appearancePreferences";
import { useReduceMotionEnabled } from "../../lib/appState";
import { useAppearancePreferences } from "../settings/appearance/AppearancePreferencesProvider";
import {
  aimSendFlight,
  claimSendFlight,
  currentSendFlight,
  endSendFlight,
  type SendFlight,
  type SendFlightCorners,
  type SendFlightOrigin,
  subscribeSendFlight,
} from "./BotSendFlight.logic";

// A sent message rises out of the composer into its place, growing to full size as it lands.
// Transform and opacity only, so the list measures the row once and stays at its end.
export const SENT_MESSAGE_ENTERING = new Keyframe({
  0: { opacity: 0.4, transform: [{ translateY: 56 }, { scale: 0.96 }] },
  100: {
    opacity: 1,
    transform: [{ translateY: 0 }, { scale: 1 }],
    easing: Easing.bezier(0.32, 0.72, 0, 1),
  },
})
  .duration(340)
  .reduceMotion(ReduceMotion.System);
// With Reduce Motion a bot chat's sent message still fades in rather than popping.
const SENT_MESSAGE_FADE = FadeIn.duration(150).reduceMotion(ReduceMotion.Never);

const FLIGHT_SPRING = { damping: 30, stiffness: 300, overshootClamping: true };
// A hidden row shows by then whatever happened to its flight, such as a recycled row.
const FLIGHT_RELEASE_MS = 700;
// About the first 120ms of the spring, in which the text takes on its bubble.
const BECOME_BUBBLE = 0.67;
// The user bubble's px-3.5 py-2.5.
const BUBBLE_PADDING_X = 14;
const BUBBLE_PADDING_Y = 10;
const BUBBLE_RADIUS = 20;

const FlightTargetContext = createContext<{
  readonly bubble: AnimatedRef<View>;
  readonly onLayout: (event: LayoutChangeEvent, corners: SendFlightCorners) => void;
} | null>(null);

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
  const [origin] = useState(() =>
    props.enterAnimated && !reduceMotion ? claimSendFlight(Date.now()) : null,
  );
  if (origin !== null) {
    return (
      <FlyingSentMessageRow origin={origin} className={props.className}>
        {props.children}
      </FlyingSentMessageRow>
    );
  }
  return (
    <Animated.View
      className={props.className}
      {...(props.enterAnimated
        ? { entering: reduceMotion ? SENT_MESSAGE_FADE : SENT_MESSAGE_ENTERING }
        : {})}
    >
      {props.children}
    </Animated.View>
  );
}

function FlyingSentMessageRow(props: {
  readonly origin: SendFlightOrigin;
  readonly className: string;
  readonly children: ReactNode;
}) {
  const { origin } = props;
  const ref = useAnimatedRef<View>();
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
  const onLayout = (event: LayoutChangeEvent, corners: SendFlightCorners) => {
    const { width, height } = event.nativeEvent.layout;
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
    aimSendFlight(origin, { ref, width, height, corners, progress, landed });
  };
  return (
    <FlightTargetContext value={{ bubble: ref, onLayout }}>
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
  const height = useSharedValue(0);
  const progress = target?.progress ?? idle;
  const landed = target?.landed ?? idle;
  const targetRef = target?.ref ?? null;
  // Both measured in window points the same way as the composer, so status bar offsets cancel.
  const startX = origin.x - props.rootFrame.x - BUBBLE_PADDING_X;
  const startCenterY = origin.centerY - props.rootFrame.y;
  const boxStyle = useAnimatedStyle(() => {
    const boxHeight = height.get();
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
    return {
      opacity: 1 - landed.get(),
      transform: [
        { translateX: startX + (to.pageX - from.pageX - startX) * p },
        { translateY: startY + (to.pageY - from.pageY - startY) * p },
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
  const textStyle = {
    fontSize: typography.fontSize,
    lineHeight: typography.lineHeight,
    fontFamily: fontFamilies.regular,
  };
  const radii = {
    borderRadius: BUBBLE_RADIUS,
    borderTopRightRadius: target?.corners.topRight ?? BUBBLE_RADIUS,
    borderBottomRightRadius: target?.corners.bottomRight ?? BUBBLE_RADIUS,
  };
  return (
    <Animated.View
      onLayout={(event) => height.set(event.nativeEvent.layout.height)}
      style={[
        {
          position: "absolute",
          left: 0,
          top: 0,
          // Laid out at the bubble's width once it is known, so the text never rewraps mid-flight.
          width: target?.width ?? origin.width + BUBBLE_PADDING_X * 2,
          paddingHorizontal: BUBBLE_PADDING_X,
          paddingVertical: BUBBLE_PADDING_Y,
        },
        boxStyle,
      ]}
    >
      <Animated.View
        className="absolute inset-0 bg-bot-chat-user-bubble"
        style={[radii, bubbleStyle]}
      />
      <Animated.View style={composerTextStyle}>
        <Text className="text-foreground" style={textStyle}>
          {origin.text}
        </Text>
      </Animated.View>
      <Animated.View
        className="absolute"
        style={[
          { left: BUBBLE_PADDING_X, right: BUBBLE_PADDING_X, top: BUBBLE_PADDING_Y },
          bubbleStyle,
        ]}
      >
        <Text className="text-user-bubble-foreground" style={textStyle}>
          {origin.text}
        </Text>
      </Animated.View>
    </Animated.View>
  );
}
