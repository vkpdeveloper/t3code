import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { msg } from "gt-i18n";
import { useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";

/** Turns the bot's message notifications off and on; a question or approval still notifies. */
export function BotMuteButton(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const { entry } = props;
  const canOperate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const [pending, setPending] = useState(false);
  const muted = entry.bot.muted;
  return (
    <Button
      label={muted ? m(msg("Unmute")) : m(msg("Mute"))}
      icon={muted ? "bell" : "bell.slash"}
      tone="secondary"
      fullWidth
      disabled={!canOperate}
      loading={pending}
      onPress={() => {
        setPending(true);
        void runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, muted: !muted },
        }).then((result) => {
          setPending(false);
          alertBotFailure(
            muted ? m(msg("Could not unmute the bot")) : m(msg("Could not mute the bot")),
            result,
            m,
          );
        });
      }}
    />
  );
}
