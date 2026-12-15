import { useAtomValue } from "@effect/atom-react";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";

import { Button } from "../../components/ui/Button";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";

/** Turns the bot's message notifications off and on; a question or approval still notifies. */
export function BotMuteButton(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const updateBot = useAtomCommand(serverEnvironment.updateBot, "bot mute");
  const canOperate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const [pending, setPending] = useState(false);
  const muted = entry.bot.muted;
  return (
    <Button
      label={muted ? gt`Unmute` : gt`Mute`}
      accessibilityLabel={muted ? gt`Unmute notifications` : gt`Mute notifications`}
      icon={muted ? "bell" : "bell.slash"}
      tone="secondary"
      fullWidth
      disabled={!canOperate}
      loading={pending}
      onPress={() => {
        setPending(true);
        void updateBot({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, muted: !muted },
        }).then((result) => {
          setPending(false);
          alertBotFailure(
            muted ? gt`Could not unmute the bot` : gt`Could not mute the bot`,
            result,
            m,
          );
        });
      }}
    />
  );
}
