import { NativeThemeHost } from "./ui/NativeThemeHost.android";
import { Box, ExtendedFloatingActionButton, Icon, Text } from "@expo/ui/jetpack-compose";
import { defaultMinSize, height, size } from "@expo/ui/jetpack-compose/modifiers";
import { useGT } from "gt-react-native";
import { I18nManager, View, type StyleProp, type ViewStyle } from "react-native";
import Animated from "react-native-reanimated";
import { useAndroidControlSizing } from "./ui/useAndroidControlSizing";
import { useAppearancePreferences } from "../features/settings/appearance/AppearancePreferencesProvider";
import { resolveScaledTextRole } from "../lib/appearancePreferences";
import { useReduceMotionEnabled } from "../lib/appState";

/** Compose animates the width and takes the tap; the host follows the button's size. */
export function ScrollComposeButton(props: {
  readonly expanded: boolean;
  readonly onPress: () => void;
  /** Shrinks and fades out while staying mounted, so it can come back the same way. */
  readonly hidden?: boolean;
  readonly size?: number;
  readonly className?: string;
  readonly style?: StyleProp<ViewStyle>;
}) {
  const gt = useGT();
  const reduceMotion = useReduceMotionEnabled();
  const { appearance, themeVariables: colors } = useAppearancePreferences();
  const typography = resolveScaledTextRole("footnote", appearance.baseFontSize);
  const { iconSize, fabSize: scaledFabSize } = useAndroidControlSizing();
  const fabSize = props.size ?? scaledFabSize;
  const nativeSize = Math.max(56, fabSize);
  const scale = fabSize / nativeSize;
  const nativeIconSize = Math.round(iconSize / scale);
  const hidden = props.hidden ?? false;
  const label = gt`New thread`;
  // The button is drawn scaled into the top end corner of its host; hiding shrinks it to its centre.
  const centreX = (I18nManager.isRTL ? scale / 2 : 1 - scale / 2) * 100;
  const centreY = (scale / 2) * 100;
  return (
    <View
      pointerEvents="box-none"
      className={props.className}
      style={[{ left: 20 }, props.style, { height: fabSize, alignItems: "flex-end" }]}
    >
      <Animated.View
        accessible={!hidden}
        accessibilityRole="button"
        accessibilityLabel={label}
        accessibilityActions={[{ name: "activate" }]}
        onAccessibilityAction={props.onPress}
        importantForAccessibility={hidden ? "no-hide-descendants" : "auto"}
        pointerEvents={hidden ? "none" : "box-none"}
        style={{
          opacity: hidden ? 0 : 1,
          transform: [{ scale: hidden ? 0.6 : 1 }],
          transformOrigin: `${centreX}% ${centreY}%`,
          transitionProperty: ["opacity", "transform"],
          transitionDuration: reduceMotion ? 0 : 150,
        }}
      >
        <View
          pointerEvents="box-none"
          importantForAccessibility="no-hide-descendants"
          style={{
            transform: [{ scale }],
            transformOrigin: I18nManager.isRTL ? "top left" : "top right",
          }}
        >
          <NativeThemeHost matchContents ignoreSafeAreaKeyboardInsets>
            <ExtendedFloatingActionButton
              expanded={props.expanded}
              containerColor={colors["--color-primary"]}
              onClick={props.onPress}
              modifiers={[defaultMinSize({ minWidth: nativeSize }), height(nativeSize)]}
            >
              <ExtendedFloatingActionButton.Icon>
                <Box modifiers={[size(nativeIconSize, nativeIconSize)]}>
                  <Icon
                    source={require("../../assets/icons/compose.xml")}
                    size={nativeIconSize}
                    tint={colors["--color-primary-foreground"]}
                  />
                </Box>
              </ExtendedFloatingActionButton.Icon>
              <ExtendedFloatingActionButton.Text>
                <Text
                  color={colors["--color-primary-foreground"]}
                  style={{
                    fontSize: typography.fontSize / scale,
                    lineHeight: typography.lineHeight / scale,
                    fontWeight: "500",
                  }}
                >
                  {label}
                </Text>
              </ExtendedFloatingActionButton.Text>
            </ExtendedFloatingActionButton>
          </NativeThemeHost>
        </View>
      </Animated.View>
    </View>
  );
}
