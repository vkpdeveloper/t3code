import { useAtomValue } from "@effect/atom-react";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";

import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";
import { showBotToast } from "./BotToast";

interface BotSwitch {
  readonly on: boolean;
  readonly canChange: boolean;
  readonly pending: boolean;
  readonly toggle: () => void;
}

const toast = (message: string) => showBotToast({ message });

/** Stops the bot from starting anything by itself, and lets it again. `say` tells what that means. */
export function useBotPause(
  entry: EnvironmentBot,
  say: (message: string) => void = toast,
): BotSwitch {
  const gt = useGT();
  const m = useMessages();
  const { bot, environmentId } = entry;
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused, "bot pause");
  const canChange = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(environmentId));
  const [pending, setPending] = useState(false);
  const toggle = async () => {
    const paused = !bot.paused;
    setPending(true);
    const result = await setPaused({ environmentId, input: { botId: bot.id, paused } });
    setPending(false);
    alertBotFailure(paused ? gt`Could not pause the bot` : gt`Could not resume the bot`, result, m);
    if (paused && result._tag === "Success") {
      say(gt`Paused. It won't start anything until you resume.`);
    }
  };
  return { on: bot.paused, canChange, pending, toggle: () => void toggle() };
}

/** Turns the bot's message notifications off and on; a question or approval still notifies. */
export function useBotMute(
  entry: EnvironmentBot,
  say: (message: string) => void = toast,
): BotSwitch {
  const gt = useGT();
  const m = useMessages();
  const { bot, environmentId } = entry;
  const updateBot = useAtomCommand(serverEnvironment.updateBot, "bot mute");
  const canChange = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const [pending, setPending] = useState(false);
  const toggle = async () => {
    const muted = !bot.muted;
    setPending(true);
    const result = await updateBot({ environmentId, input: { botId: bot.id, muted } });
    setPending(false);
    alertBotFailure(muted ? gt`Could not mute the bot` : gt`Could not unmute the bot`, result, m);
    if (muted && result._tag === "Success") say(gt`Muted. It can still ask for your OK.`);
  };
  return { on: bot.muted, canChange, pending, toggle: () => void toggle() };
}
