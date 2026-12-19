import type { ComponentProps, ReactNode } from "react";
import { Platform, Pressable, View } from "react-native";
import { GestureDetector } from "react-native-gesture-handler";

import { cn } from "../../lib/cn";
import { useHoverGesture } from "../../lib/useHoverGesture";

// Gives a scroll the touch first, so rows do not flash as the list moves.
const PRESS_DELAY_MS = Platform.OS === "android" ? 50 : 80;

// iPhones do not emit pointer hover events; skipping Gesture.Hover() avoids mounting a native
// gesture recognizer and overlay View on every touch list row.
const SUPPORTS_POINTER_HOVER = Platform.OS !== "ios" || Platform.isPad;

type RowPressableProps = Omit<ComponentProps<typeof Pressable>, "children"> & {
  readonly children: ReactNode;
  /** Background shown while the row is hovered or pressed. */
  readonly interactionClassName?: string;
  readonly interactionOpacity?: number;
};

function RowPressableBase({
  hovered,
  children,
  className,
  interactionClassName = "bg-row-hover",
  interactionOpacity = 1,
  unstable_pressDelay = PRESS_DELAY_MS,
  ...props
}: RowPressableProps & { readonly hovered: boolean }) {
  // On Android a row with a ripple already shows the press.
  const showsPressed = Platform.OS !== "android" || props.android_ripple == null;
  return (
    <Pressable
      {...props}
      unstable_pressDelay={unstable_pressDelay}
      className={cn("relative overflow-hidden", className)}
    >
      {({ pressed }) => (
        <>
          {/* Mounted only while hovered or pressed, so list rows skip a native view each. */}
          {hovered || (pressed && showsPressed) ? (
            <View
              pointerEvents="none"
              className={cn("absolute inset-0", interactionClassName)}
              style={{ opacity: interactionOpacity }}
            />
          ) : null}
          {children}
        </>
      )}
    </Pressable>
  );
}

function HoverableRowPressable(props: RowPressableProps) {
  const { hovered, hoverGesture } = useHoverGesture(props.disabled ?? false);
  return (
    <GestureDetector gesture={hoverGesture}>
      <RowPressableBase {...props} hovered={hovered} />
    </GestureDetector>
  );
}

export function RowPressable(props: RowPressableProps) {
  return SUPPORTS_POINTER_HOVER ? (
    <HoverableRowPressable {...props} />
  ) : (
    <RowPressableBase {...props} hovered={false} />
  );
}
