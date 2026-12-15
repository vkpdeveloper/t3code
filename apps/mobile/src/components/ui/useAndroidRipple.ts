import { Platform, type PressableAndroidRippleConfig } from "react-native";

import { useAppearancePreferences } from "../../features/settings/appearance/AppearancePreferencesProvider";

/** iOS dims a pressed control; Android answers with `useAndroidRipple` instead. */
export const iosPressedClassName = Platform.OS === "android" ? undefined : "active:opacity-70";

/**
 * Material press feedback for an Android Pressable, drawn over its content. With `radius` it is a
 * borderless circle for icon buttons; otherwise it fills the bounds, and a rounded container needs
 * `overflow-hidden` to keep its corners.
 */
export function useAndroidRipple(radius?: number): PressableAndroidRippleConfig | undefined {
  const { themeVariables } = useAppearancePreferences();
  if (Platform.OS !== "android") return undefined;
  return {
    color: themeVariables["--color-foreground"],
    // The framework's default highlight strength (colorControlHighlight is 12%).
    alpha: 0.12,
    borderless: radius !== undefined,
    radius,
    foreground: true,
  };
}
