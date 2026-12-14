import { NativeThemeHost } from "./NativeThemeHost.android";
import { Switch as ComposeSwitch } from "@expo/ui/jetpack-compose";
import { useState } from "react";
import { Pressable, View } from "react-native";
import type { ThemedSwitchProps } from "./NativeSwitch.types";

import { useControlTheme } from "./useControlTheme";
import { useAndroidRipple } from "./useAndroidRipple";

/** RN Pressable must own touch: Compose-handled switch taps can activate the parent row instead. */
export function NativeSwitch(props: ThemedSwitchProps) {
  const { colors } = useControlTheme();
  const ripple = useAndroidRipple(20);
  const value = Boolean(props.value);
  // Flip the thumb on tap rather than after the owner's round trip; a new `value` takes over.
  const [optimistic, setOptimistic] = useState({ value, checked: value });
  if (optimistic.value !== value) setOptimistic({ value, checked: value });
  const checked = optimistic.checked;

  return (
    <Pressable
      disabled={props.disabled}
      onPress={() => {
        setOptimistic({ value, checked: !checked });
        props.onValueChange?.(!checked);
      }}
      android_ripple={ripple}
      accessibilityLabel={props.accessibilityLabel}
      accessibilityHint={props.accessibilityHint}
      accessibilityRole="switch"
      accessibilityState={{ checked, disabled: Boolean(props.disabled) }}
      style={props.style}
      testID={props.testID}
    >
      <View importantForAccessibility="no-hide-descendants" pointerEvents="none">
        <NativeThemeHost ignoreSafeAreaKeyboardInsets style={{ width: 52, height: 48 }}>
          <ComposeSwitch
            value={checked}
            enabled={!props.disabled}
            colors={{
              checkedTrackColor: colors["--color-switch-active-track"],
              checkedThumbColor: colors["--color-switch-active-thumb"],
              checkedBorderColor: colors["--color-switch-active-track"],
              uncheckedTrackColor: colors["--color-switch-inactive-track"],
              uncheckedThumbColor: colors["--color-switch-inactive-thumb"],
              uncheckedBorderColor: colors["--color-switch-inactive-thumb"],
            }}
          />
        </NativeThemeHost>
      </View>
    </Pressable>
  );
}
