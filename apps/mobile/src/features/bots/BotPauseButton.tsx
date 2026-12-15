import { useAtomValue } from "@effect/atom-react";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";

import { Button } from "../../components/ui/Button";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";

/** Stops the bot from running, and lets it run again. */
export function BotPauseButton(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused, "bot pause");
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  const [pending, setPending] = useState(false);
  const paused = entry.bot.paused;
  return (
    <Button
      label={paused ? gt`Resume` : gt`Pause`}
      icon={paused ? "play" : "pause"}
      tone="secondary"
      fullWidth
      disabled={!canOperate}
      loading={pending}
      onPress={() => {
        setPending(true);
        void setPaused({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, paused: !paused },
        }).then((result) => {
          setPending(false);
          alertBotFailure(
            paused ? gt`Could not resume the bot` : gt`Could not pause the bot`,
            result,
            m,
          );
        });
      }}
    />
  );
}
