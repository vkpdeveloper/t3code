import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { msg } from "gt-i18n";

import { useMessages } from "../../i18n/messages.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { confirm } from "../../ui/uikit.ts";
import { alertBotFailure } from "./botFailureAlert.ts";

/** Clears a bot's chat after a confirm. `clear` resolves whether the chat was cleared. */
export function useClearBotChat(entry: EnvironmentBot) {
  const m = useMessages();
  const { bot, environmentId } = entry;
  const canClear = useAtomValue(serverEnvironment.clearBotChat.permissionAtom(environmentId));
  const clear = async (): Promise<boolean> => {
    const confirmed = await confirm({
      title: m(msg`Clear ${{ name: bot.name }}'s chat?`),
      message: m(
        msg(
          "The whole conversation is deleted and it starts fresh. Its settings, routines, files and memory stay.",
        ),
      ),
      confirmText: m(msg("Clear chat")),
      destructive: true,
    });
    if (!confirmed) return false;
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.clearBotChat, {
      environmentId,
      input: { botId: bot.id },
    });
    alertBotFailure(m(msg("Could not clear the chat")), result, m);
    return result._tag === "Success";
  };
  return { canClear, clear };
}
