import { useGT } from "gt-react-native";

import { Button } from "../../components/ui/Button";
import type { EnvironmentBot } from "../../state/bots";
import { useBotPause } from "./useBotSwitches";

export function BotPauseButton(props: {
  readonly entry: EnvironmentBot;
  readonly say?: (message: string) => void;
}) {
  const gt = useGT();
  const pause = useBotPause(props.entry, props.say);
  return (
    <Button
      label={pause.on ? gt`Resume` : gt`Pause`}
      icon={pause.on ? "play" : "pause"}
      tone="secondary"
      fullWidth
      disabled={!pause.canChange}
      loading={pause.pending}
      onPress={pause.toggle}
    />
  );
}
