import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import { msg } from "gt-i18n";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { useTextRoles } from "../../ui/typography.ts";

/** The message the draft replies to, above the composer, until it is sent or cancelled. */
export function ComposerReplyCard(props: {
  readonly reply: ResponseContextRecord;
  /** Who wrote the message unless `reply.author` says it was the user. */
  readonly botName: string;
  readonly onCancel: () => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        paddingLeft: 12,
        paddingRight: 4,
        paddingTop: 4,
        paddingBottom: 4,
      }}
      style={{ background: theme.groupedCard, cornerRadius: 16 }}
    >
      <View
        layout={{ width: 2, alignSelf: "stretch" }}
        style={{ background: theme.muted, cornerRadius: 1 }}
      />
      <View layout={{ flex: 1, minWidth: 0, gap: 2 }}>
        <Text
          fontSize={size("caption")}
          fontWeight="medium"
          color={theme.foreground}
          numberOfLines={1}
          iosRenderer="core-text"
        >
          {props.reply.author === "user"
            ? m(msg("Replying to yourself"))
            : m(msg`Replying to ${{ name: props.botName }}`)}
        </Text>
        <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={2}>
          {props.reply.citation.text.replace(/\s+/g, " ").trim()}
        </Text>
      </View>
      <Pressable
        onPress={props.onCancel}
        accessibilityTitle={m(msg("Cancel reply"))}
        layout={{
          width: MIN_TOUCH_TARGET,
          height: MIN_TOUCH_TARGET,
          alignItems: "center",
          justifyContent: "center",
        }}
        style={{ cornerRadius: MIN_TOUCH_TARGET / 2 }}
      >
        <Icon name="xmark" size={14} color={theme.iconMuted} />
      </Pressable>
    </View>
  );
}
