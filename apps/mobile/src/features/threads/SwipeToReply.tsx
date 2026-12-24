import * as Haptics from "../../lib/haptics";
import { createContext, useEffectEvent, useState, type ReactNode } from "react";
import { View } from "react-native";
import { Gesture, GestureDetector } from "react-native-gesture-handler";
import Animated, {
  interpolate,
  runOnJS,
  useAnimatedStyle,
  useSharedValue,
  withSpring,
} from "react-native-reanimated";

import { SymbolView } from "../../components/ui/AppSymbol";

// Past this a release replies; the message slides on with resistance after it.
const REPLY_DISTANCE = 64;
// Rightward only, and only once it is clearly sideways, so the feed scroll keeps vertical drags.
const ACTIVATE_X = 16;
const FAIL_X = -12;
const FAIL_Y = 12;
// Starts at the screen's leading edge belong to the system back gesture.
const EDGE = 28;
const SETTLE = { damping: 22, stiffness: 260 };

/** Takes the press for a menu; false when a swipe already has it. Null outside a swipeable message. */
export const HoldSwipeContext = createContext<(() => boolean) | null>(null);

function pullOffset(translationX: number) {
  "worklet";
  if (translationX <= 0) return 0;
  if (translationX <= REPLY_DISTANCE) return translationX;
  return REPLY_DISTANCE + (translationX - REPLY_DISTANCE) * 0.25;
}

/**
 * Swipe a message right to reply to it, the user's own too. Renders the message alone without
 * `onReply`. `alignEnd` spans the row and keeps the message at its trailing side.
 */
export function SwipeToReply(props: {
  readonly onReply: (() => void) | undefined;
  readonly alignEnd?: boolean;
  readonly children: ReactNode;
}) {
  if (props.onReply === undefined) {
    return props.alignEnd === true ? (
      <View className="items-end self-stretch">{props.children}</View>
    ) : (
      props.children
    );
  }
  return (
    <SwipeToReplyFor onReply={props.onReply} alignEnd={props.alignEnd === true}>
      {props.children}
    </SwipeToReplyFor>
  );
}

function SwipeToReplyFor(props: {
  readonly onReply: () => void;
  readonly alignEnd: boolean;
  readonly children: ReactNode;
}) {
  const offset = useSharedValue(0);
  const armed = useSharedValue(false);
  const held = useSharedValue(false);
  const reply = useEffectEvent(() => props.onReply());
  const tick = useEffectEvent(() => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
  });
  const [hold] = useState(() => () => {
    if (offset.get() !== 0) return false;
    held.set(true);
    return true;
  });
  const [gesture] = useState(() =>
    Gesture.Pan()
      .activeOffsetX(ACTIVATE_X)
      .failOffsetX(FAIL_X)
      .failOffsetY([-FAIL_Y, FAIL_Y])
      .hitSlop({ left: -EDGE })
      .onBegin(() => held.set(false))
      .onUpdate((event) => {
        if (held.get()) return;
        offset.set(pullOffset(event.translationX));
        const crossed = event.translationX >= REPLY_DISTANCE;
        if (crossed === armed.get()) return;
        armed.set(crossed);
        if (crossed) runOnJS(tick)();
      })
      .onEnd(() => {
        if (armed.get()) runOnJS(reply)();
      })
      .onFinalize(() => {
        armed.set(false);
        offset.set(withSpring(0, SETTLE));
      }),
  );
  const messageStyle = useAnimatedStyle(() => ({
    transform: [{ translateX: offset.get() }],
  }));
  const iconStyle = useAnimatedStyle(() => {
    const progress = interpolate(offset.get(), [0, REPLY_DISTANCE], [0, 1], "clamp");
    return { opacity: progress, transform: [{ scale: 0.6 + progress * 0.4 }] };
  });

  return (
    <GestureDetector gesture={gesture}>
      <View className={props.alignEnd ? "self-stretch" : undefined}>
        <Animated.View
          pointerEvents="none"
          style={iconStyle}
          className="absolute bottom-0 left-2 top-0 justify-center"
        >
          <View className="size-8 items-center justify-center rounded-full bg-subtle">
            <SymbolView
              name="arrow.uturn.backward"
              size={16}
              tintColorClassName="accent-icon-muted"
            />
          </View>
        </Animated.View>
        <Animated.View style={messageStyle} className={props.alignEnd ? "items-end" : undefined}>
          <HoldSwipeContext value={hold}>{props.children}</HoldSwipeContext>
        </Animated.View>
      </View>
    </GestureDetector>
  );
}
