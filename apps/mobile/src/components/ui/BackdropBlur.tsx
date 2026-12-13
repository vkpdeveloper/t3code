import { BlurTargetView, BlurView } from "expo-blur";
import { createRef, type ComponentRef, type ReactNode } from "react";
import { StyleSheet, View } from "react-native";

import { useAppearancePreferences } from "../../features/settings/appearance/AppearancePreferencesProvider";

// Android blurs only what sits inside a BlurTargetView, so the app's screens render in this one
// and overlays outside it can blur them. On iOS it is a plain view.
const appBlurTarget = createRef<ComponentRef<typeof View>>();

export function AppBlurTarget(props: { readonly children: ReactNode }) {
  return (
    <BlurTargetView ref={appBlurTarget} style={styles.fill}>
      {props.children}
    </BlurTargetView>
  );
}

/**
 * Blurs the whole app behind an overlay. Android before 12 has no fast blur, so it gets the dim
 * layer alone.
 */
export function BackdropBlur() {
  const { themeAppearance } = useAppearancePreferences();
  return (
    <>
      <BlurView
        pointerEvents="none"
        intensity={40}
        tint={themeAppearance === "dark" ? "dark" : "light"}
        blurMethod="dimezisBlurViewSdk31Plus"
        blurTarget={appBlurTarget}
        style={StyleSheet.absoluteFill}
      />
      <View pointerEvents="none" className="absolute inset-0 bg-black/25" />
    </>
  );
}

const styles = StyleSheet.create({ fill: { flex: 1 } });
