import { useAtomValue } from "@effect/atom-react";
import { useGT, useMessages } from "gt-react-native";

import * as Dialog from "../../components/ui/Dialog";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";

/** Clears a bot's chat after the same confirm its Settings page asks. */
export function useClearBotChat(entry: EnvironmentBot) {
  const gt = useGT();
  const m = useMessages();
  const { bot, environmentId } = entry;
  const clearChat = useAtomCommand(serverEnvironment.clearBotChat, "bot clear chat");
  const canClear = useAtomValue(serverEnvironment.clearBotChat.permissionAtom(environmentId));
  const clear = () =>
    Dialog.confirm({
      title: gt`Clear ${{ name: bot.name }}'s chat?`,
      message: gt`The whole conversation is deleted and it starts fresh. Its settings, routines, files and memory stay.`,
      confirmText: gt`Clear chat`,
      destructive: true,
      onConfirm: () => {
        void (async () => {
          const result = await clearChat({ environmentId, input: { botId: bot.id } });
          if (result._tag !== "Success") alertBotFailure(gt`Could not clear the chat`, result, m);
        })();
      },
    });
  return { canClear, clear };
}
