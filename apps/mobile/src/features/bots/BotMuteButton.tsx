import { useAtomValue } from "@effect/atom-react";
import { useGT } from "gt-react-native";

import { Button } from "../../components/ui/Button";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";

/** Turns the bot's message notifications off and on; a question or approval still notifies. */
export function BotMuteButton(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const updateBot = useAtomCommand(serverEnvironment.updateBot, "bot mute");
  const canOperate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const muted = entry.bot.muted;
  return (
    <Button
      label={muted ? gt({ context: "bot notifications are off" })`Muted` : gt`Mute`}
      accessibilityLabel={muted ? gt`Muted. Turn notifications back on` : gt`Mute notifications`}
      icon={muted ? "bell.slash" : "bell"}
      tone="secondary"
      fullWidth
      disabled={!canOperate}
      onPress={() =>
        void updateBot({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, muted: !muted },
        })
      }
    />
  );
}
