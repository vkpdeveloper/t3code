import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotThreadNote } from "@t3tools/contracts/bot";
import { useGT } from "gt-react-native";
import type { ReactNode } from "react";
import { View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { BotGuestAvatar } from "./BotGuestAvatar";

/**
 * The user tagging one of their bots, or the bot's answer, in any thread. Marked as the bot's, so
 * it never reads as the thread's agent; the agent does not see it.
 */
export function BotNoteBubble(props: {
  readonly note: BotThreadNote;
  /** The thread's machine, where a bot on it loads its pet. */
  readonly environmentId: EnvironmentId;
  /** The answer, drawn as the feed draws markdown. */
  readonly body: ReactNode;
}) {
  const gt = useGT();
  const { note } = props;
  const name = note.bot.name;
  const petEnvironment = note.bot.machine === undefined ? props.environmentId : null;
  const where = note.bot.machine === undefined ? name : `${name} · ${note.bot.machine}`;
  if (note.author === "user") {
    return (
      <View className="mb-4 items-end gap-1 px-1">
        <View className="max-w-[85%] rounded-[20px] border-continuous bg-user-bubble px-4 py-2.5">
          <Text className="text-base text-user-bubble-foreground" selectable>
            {note.text}
          </Text>
        </View>
        <View className="flex-row items-center gap-1">
          <BotGuestAvatar environmentId={petEnvironment} pet={note.bot.pet} size={14} />
          <Text className="text-xs text-foreground-secondary">
            {note.status === "waiting"
              ? gt`For ${{ name }} · waiting for an answer`
              : gt`For ${{ name }}`}
          </Text>
        </View>
      </View>
    );
  }
  return (
    <View className="mb-5 flex-row items-start gap-2 px-1">
      <BotGuestAvatar environmentId={petEnvironment} pet={note.bot.pet} size={26} />
      <View className="max-w-[85%] shrink rounded-[20px] border-continuous border border-border bg-card px-4 py-3">
        <Text className="pb-1 text-xs font-t3-medium text-foreground-secondary">
          {gt`${{ where }} · not sent to the agent`}
        </Text>
        {props.body}
      </View>
    </View>
  );
}
