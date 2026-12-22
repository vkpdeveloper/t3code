import { type ReactNode, useLayoutEffect, useRef } from "react";
import {
  GestureRecognizerState,
  PanGestureRecognizer,
  View,
  type ViewProps,
  type ViewRef,
} from "nitro-ui-renderer";

import { Icon } from "../../ui/Icon.tsx";
import { useTheme } from "../../ui/theme.ts";
import { impactHaptic } from "../../ui/uikit.ts";

// Past this a release replies; the message slides on with resistance after it.
const REPLY_DISTANCE = 64;

function pullOffset(x: number): number {
  if (x <= 0) return 0;
  return x <= REPLY_DISTANCE ? x : REPLY_DISTANCE + (x - REPLY_DISTANCE) * 0.25;
}

type PullParts = {
  message: ViewRef | null;
  icon: ViewRef | null;
  onReply: (() => void) | undefined;
};

// Drives the native views itself, so a drag never re-renders the row.
function replyPan(parts: PullParts): PanGestureRecognizer {
  let armed = false;
  const recognizer = new PanGestureRecognizer();
  recognizer.maximumNumberOfTouches = 1;
  // Rightward and clearly sideways only, so the list keeps its vertical drags.
  recognizer.gestureRecognizerShouldBegin = (gesture, view) => {
    if (parts.onReply === undefined) return false;
    const moved = gesture.translation(view);
    const { x, y } = moved.x === 0 && moved.y === 0 ? gesture.velocity(view) : moved;
    return x > 0 && x > Math.abs(y) * 1.5;
  };
  recognizer.onPan = (gesture, view) => {
    const { message, icon } = parts;
    if (message === null || icon === null) return;
    const { x } = gesture.translation(view);
    switch (gesture.state) {
      case GestureRecognizerState.Began:
      case GestureRecognizerState.Changed: {
        const progress = Math.min(1, Math.max(0, x / REPLY_DISTANCE));
        message.setTranslation(pullOffset(x), 0, 0);
        icon.opacity = progress;
        icon.setScale(0.6 + progress * 0.4, 0.6 + progress * 0.4, 1);
        const crossed = x >= REPLY_DISTANCE;
        if (crossed && !armed) impactHaptic();
        armed = crossed;
        return;
      }
      case GestureRecognizerState.Ended:
      case GestureRecognizerState.Cancelled:
      case GestureRecognizerState.Failed: {
        if (armed && gesture.state === GestureRecognizerState.Ended) parts.onReply?.();
        armed = false;
        message
          .animateSpring(0.3, 0.85, () => {
            message.setTranslation(0, 0, 0);
            icon.opacity = 0;
          })
          .startAnimation();
        return;
      }
      default:
        return;
    }
  };
  return recognizer;
}

/**
 * Swipe a message right to reply to it, the user's own too. Without `onReply` it only lays the
 * message out.
 */
export function SwipeToReply(props: {
  readonly onReply: (() => void) | undefined;
  readonly layout: ViewProps["layout"];
  readonly children: ReactNode;
}) {
  const theme = useTheme();
  const { onReply } = props;
  const viewRef = useRef<ViewRef | null>(null);
  const messageRef = useRef<ViewRef | null>(null);
  const iconRef = useRef<ViewRef | null>(null);
  const partsRef = useRef<PullParts>({ message: null, icon: null, onReply });
  useLayoutEffect(() => {
    partsRef.current.message = messageRef.current;
    partsRef.current.icon = iconRef.current;
    partsRef.current.onReply = onReply;
  });
  useLayoutEffect(() => {
    const view = viewRef.current;
    if (view === null) return;
    const recognizer = replyPan(partsRef.current);
    view.setGestureRecognizers([recognizer]);
    return () => {
      view.setGestureRecognizers([]);
      recognizer.dispose();
    };
  }, []);
  return (
    <View ref={viewRef}>
      <View
        ref={iconRef}
        layout={{ position: "absolute", left: 8, top: 0, bottom: 0, justifyContent: "center" }}
        style={{ opacity: 0 }}
      >
        <View
          layout={{ width: 32, height: 32, alignItems: "center", justifyContent: "center" }}
          style={{ background: theme.subtle, cornerRadius: 16 }}
        >
          <Icon name="arrow.uturn.backward" size={16} color={theme.iconMuted} />
        </View>
      </View>
      <View ref={messageRef} layout={props.layout}>
        {props.children}
      </View>
    </View>
  );
}
