import { Text, View, type ViewProps } from "nitro-ui-renderer";

import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";

/** A mark on a pet: how many replies are new, or "!" while it needs the user. Nothing at zero. */
export function BotBadge(props: {
  readonly needsYou: boolean;
  readonly unread: number;
  readonly layout?: ViewProps["layout"];
}) {
  const theme = useTheme();
  const size = useTextRoles();
  if (!props.needsYou && props.unread === 0) return null;
  const fontSize = size("micro");
  const height = Math.max(18, Math.round(fontSize * 1.6));
  return (
    <View
      layout={{
        minWidth: height,
        height,
        alignItems: "center",
        justifyContent: "center",
        paddingLeft: 5,
        paddingRight: 5,
        ...props.layout,
      }}
      style={{
        background: props.needsYou ? theme.warning : theme.primary,
        cornerRadius: height / 2,
      }}
    >
      <Text
        fontSize={fontSize}
        fontWeight={props.needsYou ? "bold" : "medium"}
        color={props.needsYou ? theme.screen : theme.primaryForeground}
        numberOfLines={1}
        iosRenderer="core-text"
      >
        {props.needsYou ? "!" : props.unread > 99 ? "99+" : String(props.unread)}
      </Text>
    </View>
  );
}
