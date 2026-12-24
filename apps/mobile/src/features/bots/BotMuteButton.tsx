import { useGT } from "gt-react-native";

import { Button } from "../../components/ui/Button";
import type { EnvironmentBot } from "../../state/bots";
import { useBotMute } from "./useBotSwitches";

export function BotMuteButton(props: {
  readonly entry: EnvironmentBot;
  readonly say?: (message: string) => void;
}) {
  const gt = useGT();
  const mute = useBotMute(props.entry, props.say);
  return (
    <Button
      label={mute.on ? gt`Unmute` : gt`Mute`}
      accessibilityLabel={mute.on ? gt`Unmute notifications` : gt`Mute notifications`}
      icon={mute.on ? "bell" : "bell.slash"}
      tone="secondary"
      fullWidth
      disabled={!mute.canChange}
      loading={mute.pending}
      onPress={mute.toggle}
    />
  );
}
