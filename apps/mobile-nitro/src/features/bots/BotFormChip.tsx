import { Text, View } from "nitro-ui-renderer";

import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { useTextRoles } from "../../ui/typography.ts";

/** apps/mobile's Chip for the bot forms; without `onPress` it only shows its label. */
export function BotFormChip(props: {
  readonly label: string;
  readonly icon?: string;
  readonly selected?: boolean;
  readonly small?: boolean;
  readonly disabled?: boolean;
  readonly onPress?: () => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const small = props.small === true;
  const pressable = props.onPress !== undefined;
  const selected = props.selected === true;
  const color = selected ? theme.primaryForeground : pressable ? theme.foreground : theme.muted;
  const chip = (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 6,
        minHeight: pressable ? 34 : 24,
        paddingLeft: 12,
        paddingRight: 12,
        paddingTop: 4,
        paddingBottom: 4,
        maxWidth: "100%",
        borderWidth: pressable ? 1 : 0,
      }}
      style={{
        // The chips at the top of the app's lists: the rim keeps them visible on a card of any color.
        background: selected ? theme.primary : pressable ? theme.glassFallback : theme.subtle,
        borderColor: selected ? theme.primary : theme.inputBorder,
        cornerRadius: pressable ? 17 : 12,
        opacity: props.disabled === true ? 0.45 : 1,
      }}
    >
      {props.icon === undefined ? null : (
        <Icon name={props.icon} size={small ? 12 : 15} color={color} />
      )}
      <Text
        fontSize={size(small && !pressable ? "caption" : "footnote")}
        fontWeight={small ? "regular" : "medium"}
        color={color}
        numberOfLines={0}
        layout={{ flexShrink: 1 }}
      >
        {props.label}
      </Text>
    </View>
  );
  // The chip is drawn smaller than the finger-sized area that takes the press.
  return props.onPress === undefined ? (
    chip
  ) : (
    <Pressable
      onPress={props.onPress}
      disabled={props.disabled === true}
      layout={{
        minHeight: MIN_TOUCH_TARGET,
        minWidth: MIN_TOUCH_TARGET,
        justifyContent: "center",
        maxWidth: "100%",
      }}
    >
      {chip}
    </Pressable>
  );
}

/** Chips side by side, on as many lines as they need. Their touch areas bring the space between lines. */
export const CHIP_ROW_LAYOUT = { flexDirection: "row", flexWrap: "wrap", columnGap: 8 } as const;
