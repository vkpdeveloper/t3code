import * as Haptics from "../../lib/haptics";
import type { ReactNode } from "react";
import { Pressable, type PressableProps } from "react-native";

/** Tall enough to reach about 44pt; the sides meet halfway across the row's 8pt gap. */
export const REPLY_ACTION_HIT_SLOP = { top: 8, bottom: 8, left: 4, right: 4 };

/** One of the small buttons under a reply, pressed and felt like the copy button beside it. */
export function ReplyActionButton({
  size,
  onPress,
  children,
  ...props
}: Omit<PressableProps, "children" | "style" | "hitSlop" | "onPress"> & {
  readonly size: number;
  readonly onPress: () => void;
  readonly children: ReactNode;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      hitSlop={REPLY_ACTION_HIT_SLOP}
      {...props}
      onPress={() => {
        void Haptics.selectionAsync();
        onPress();
      }}
      style={({ pressed }) => ({
        width: size,
        height: size,
        alignItems: "center",
        justifyContent: "center",
        opacity: props.disabled ? 0.4 : pressed ? 0.52 : 1,
      })}
    >
      {children}
    </Pressable>
  );
}
