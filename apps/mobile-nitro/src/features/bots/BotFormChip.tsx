import { Text, View } from "nitro-ui-renderer";

import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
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
  const color = props.selected === true ? theme.primaryForeground : theme.muted;
  const layout = {
    flexDirection: "row",
    alignItems: "center",
    gap: 6,
    // A chip to press keeps a finger-sized height; one that only labels hugs its text.
    minHeight: props.onPress === undefined ? 24 : 34,
    paddingLeft: 12,
    paddingRight: 12,
    maxWidth: "100%",
  } as const;
  const style = {
    background: props.selected === true ? theme.primary : theme.subtle,
    cornerRadius: props.onPress === undefined ? 12 : 17,
    opacity: props.disabled === true ? 0.45 : 1,
  };
  const content = (
    <>
      {props.icon === undefined ? null : (
        <Icon name={props.icon} size={small ? 12 : 15} color={color} />
      )}
      <Text
        fontSize={size(small ? "caption" : "footnote")}
        fontWeight={small ? "regular" : "medium"}
        color={color}
        numberOfLines={1}
        layout={{ flexShrink: 1 }}
      >
        {props.label}
      </Text>
    </>
  );
  return props.onPress === undefined ? (
    <View layout={layout} style={style}>
      {content}
    </View>
  ) : (
    <Pressable
      onPress={props.onPress}
      disabled={props.disabled === true}
      layout={layout}
      style={style}
    >
      {content}
    </Pressable>
  );
}

/** Chips side by side, on as many lines as they need. */
export const CHIP_ROW_LAYOUT = { flexDirection: "row", flexWrap: "wrap", gap: 8 } as const;
