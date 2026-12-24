import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotThreadNote } from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import type { ReactNode } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { BotGuestAvatar } from "./BotGuestAvatar.tsx";

/**
 * The user tagging one of their bots, or the bot's answer, in any thread. Marked as the bot's, so
 * it never reads as the thread's agent; the agent does not see it. Insets itself like the
 * timeline's own messages.
 */
export function BotNoteBubble(props: {
  readonly note: BotThreadNote;
  /** The thread's machine, where a bot on it loads its pet. */
  readonly environmentId: EnvironmentId;
  /** The answer, drawn as the timeline draws markdown. */
  readonly body: ReactNode;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { note } = props;
  const name = note.bot.name;
  const petEnvironment = note.bot.machine === undefined ? props.environmentId : null;
  const where = note.bot.machine === undefined ? name : `${name} · ${note.bot.machine}`;
  if (note.author === "user") {
    return (
      <View
        layout={{
          paddingLeft: 56,
          paddingRight: 16,
          paddingTop: 14,
          paddingBottom: 8,
          alignItems: "flex-end",
          gap: 6,
        }}
      >
        <View
          layout={{ paddingLeft: 14, paddingRight: 14, paddingTop: 10, paddingBottom: 10 }}
          style={{ background: theme.userBubble, cornerRadius: 20 }}
        >
          <Text fontSize={16} lineHeight={22} color={theme.userBubbleForeground} numberOfLines={0}>
            {note.text}
          </Text>
        </View>
        <View layout={{ flexDirection: "row", alignItems: "center", gap: 4, marginRight: 2 }}>
          <BotGuestAvatar environmentId={petEnvironment} pet={note.bot.pet} size={14} />
          <Text fontSize={size("caption")} fontWeight="medium" color={theme.secondary}>
            {note.status === "waiting"
              ? m(msg`For ${{ name }} · waiting for an answer`)
              : m(msg`For ${{ name }}`)}
          </Text>
        </View>
      </View>
    );
  }
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "flex-start",
        gap: 8,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 8,
        paddingBottom: 16,
      }}
    >
      <BotGuestAvatar environmentId={petEnvironment} pet={note.bot.pet} size={26} />
      <View
        layout={{
          maxWidth: "85%",
          minWidth: 0,
          flexShrink: 1,
          gap: 4,
          borderWidth: 1,
          paddingLeft: 14,
          paddingRight: 14,
          paddingTop: 10,
          paddingBottom: 10,
        }}
        style={{ background: theme.card, borderColor: theme.border, cornerRadius: 20 }}
      >
        <Text
          fontSize={size("caption")}
          fontWeight="medium"
          color={theme.secondary}
          numberOfLines={0}
        >
          {m(msg`${{ where }} · not sent to the agent`)}
        </Text>
        {props.body}
      </View>
    </View>
  );
}
