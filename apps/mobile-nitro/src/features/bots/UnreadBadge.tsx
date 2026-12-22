import { Text, View, type ViewProps } from "nitro-ui-renderer";

import { useTheme } from "../../ui/theme.ts";

/** How many replies are new, as a small accent pill; nothing at zero. */
export function UnreadBadge(props: {
  readonly count: number;
  readonly layout?: ViewProps["layout"];
}) {
  const theme = useTheme();
  if (props.count === 0) return null;
  return (
    <View
      layout={{
        minWidth: 18,
        minHeight: 18,
        alignItems: "center",
        justifyContent: "center",
        paddingLeft: 5,
        paddingRight: 5,
        ...props.layout,
      }}
      style={{ background: theme.primary, cornerRadius: 9 }}
    >
      <Text
        fontSize={11}
        lineHeight={14}
        fontWeight="medium"
        color={theme.primaryForeground}
        numberOfLines={1}
        iosRenderer="core-text"
      >
        {props.count > 99 ? "99+" : String(props.count)}
      </Text>
    </View>
  );
}
