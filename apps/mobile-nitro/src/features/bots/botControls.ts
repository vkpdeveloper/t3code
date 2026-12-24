import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { msg } from "gt-i18n";
import { useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { alertBotFailure } from "./botFailureAlert.ts";
import { showUndoToast } from "./botUndoToast.ts";

/** Pausing and muting a bot, each saying what it stops and what it does not. */
export function useBotControls(entry: EnvironmentBot) {
  const m = useMessages();
  const { bot, environmentId } = entry;
  const canPause = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(environmentId));
  const canMute = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const [pausing, setPausing] = useState(false);
  const [muting, setMuting] = useState(false);
  const setPaused = async (paused: boolean) => {
    setPausing(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.setBotPaused, {
      environmentId,
      input: { botId: bot.id, paused },
    });
    setPausing(false);
    alertBotFailure(
      paused ? m(msg("Could not pause the bot")) : m(msg("Could not resume the bot")),
      result,
      m,
    );
    if (paused && result._tag === "Success") {
      showUndoToast(
        m(msg("Paused. It won't start anything until you resume.")),
        m(msg("Undo")),
        () => void setPaused(false),
      );
    }
  };
  const setMuted = async (muted: boolean) => {
    setMuting(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
      environmentId,
      input: { botId: bot.id, muted },
    });
    setMuting(false);
    alertBotFailure(
      muted ? m(msg("Could not mute the bot")) : m(msg("Could not unmute the bot")),
      result,
      m,
    );
    if (muted && result._tag === "Success") {
      showUndoToast(
        m(msg("Muted. It can still ask for your OK.")),
        m(msg("Undo")),
        () => void setMuted(false),
      );
    }
  };
  return {
    pause: {
      label: bot.paused ? m(msg("Resume")) : m(msg("Pause")),
      icon: bot.paused ? "play" : "pause",
      allowed: canPause,
      pending: pausing,
      toggle: () => void setPaused(!bot.paused),
    },
    mute: {
      label: bot.muted ? m(msg("Unmute")) : m(msg("Mute")),
      icon: bot.muted ? "bell" : "bell.slash",
      allowed: canMute,
      pending: muting,
      toggle: () => void setMuted(!bot.muted),
    },
  };
}

export type BotControl = ReturnType<typeof useBotControls>["pause"];
