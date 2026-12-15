import type { ComponentProps, ReactNode } from "react";
import { Platform, Pressable, View } from "react-native";
import { GestureDetector } from "react-native-gesture-handler";

import { cn } from "../../lib/cn";
import { useHoverGesture } from "../../lib/useHoverGesture";

// Gives a scroll the touch first, so rows do not flash as the list moves.
const PRESS_DELAY_MS = Platform.OS === "android" ? 50 : 80;

export function RowPressable({
  children,
  className,
  interactionClassName = "bg-row-hover",
  interactionOpacity = 1,
  unstable_pressDelay = PRESS_DELAY_MS,
  ...props
}: Omit<ComponentProps<typeof Pressable>, "children"> & {
  readonly children: ReactNode;
  /** Background shown while the row is hovered or pressed. */
  readonly interactionClassName?: string;
  readonly interactionOpacity?: number;
}) {
  const { hovered, hoverGesture } = useHoverGesture(props.disabled ?? false);
  // On Android a row with a ripple already shows the press.
  const showsPressed = Platform.OS !== "android" || props.android_ripple == null;
  return (
    <GestureDetector gesture={hoverGesture}>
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
    </GestureDetector>
  );
}
