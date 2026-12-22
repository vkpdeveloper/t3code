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

/** Stops the bot from running, and lets it run again. */
export function BotPauseButton(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const { entry } = props;
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  const [pending, setPending] = useState(false);
  const paused = entry.bot.paused;
  return (
    <Button
      label={paused ? m(msg("Resume")) : m(msg("Pause"))}
      icon={paused ? "play" : "pause"}
      tone="secondary"
      fullWidth
      disabled={!canOperate}
      loading={pending}
      onPress={() => {
        setPending(true);
        void runAtomCommand(appAtomRegistry, serverEnvironment.setBotPaused, {
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, paused: !paused },
        }).then((result) => {
          setPending(false);
          alertBotFailure(
            paused ? m(msg("Could not resume the bot")) : m(msg("Could not pause the bot")),
            result,
            m,
          );
        });
      }}
    />
  );
}
