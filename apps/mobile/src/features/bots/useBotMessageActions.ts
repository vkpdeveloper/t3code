import { useAtomValue } from "@effect/atom-react";
import { BOT_MEMORY_NOTE_MAX_LENGTH } from "@t3tools/contracts/bot";
import { botReplyExcerpt } from "@t3tools/shared/botNotifications";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";

import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";
import { showBotToast } from "./BotToast";

const NO_PERMISSION_ATOM = Atom.make(false);

/** Keeps a message as a note in the bot's memory; undefined when the user cannot. */
export function useRememberMessage(
  entry: EnvironmentBot | null,
): ((text: string) => Promise<void>) | undefined {
  const gt = useGT();
  const m = useMessages();
  const addNote = useAtomCommand(serverEnvironment.addBotMemory, "bot memory add");
  const deleteNote = useAtomCommand(serverEnvironment.deleteBotMemory, "bot memory delete");
  const permitted = useAtomValue(
    entry === null
      ? NO_PERMISSION_ATOM
      : serverEnvironment.addBotMemory.permissionAtom(entry.environmentId),
  );
  if (entry === null || !permitted) return undefined;
  const { bot, environmentId } = entry;
  return async (message) => {
    const text = botReplyExcerpt(message, BOT_MEMORY_NOTE_MAX_LENGTH);
    if (text === null) return;
    const result = await addNote({ environmentId, input: { botId: bot.id, text } });
    alertBotFailure(gt`Could not save it`, result, m);
    if (result._tag !== "Success") return;
    const noteId = result.value.note.id;
    showBotToast({
      message: gt`${{ name: bot.name }} will remember this`,
      undo: () =>
        void deleteNote({ environmentId, input: { botId: bot.id, noteId } }).then((undone) =>
          alertBotFailure(gt`Could not undo`, undone, m),
        ),
    });
  };
}
