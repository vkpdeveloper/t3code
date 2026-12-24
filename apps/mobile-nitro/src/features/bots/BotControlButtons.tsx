import { View } from "nitro-ui-renderer";

import type { EnvironmentBot } from "../../state/bots.ts";
import { Button } from "../../ui/Button.tsx";
import { type BotControl, useBotControls } from "./botControls.ts";

function ControlButton(props: { readonly control: BotControl }) {
  const { control } = props;
  return (
    <View layout={{ flexGrow: 1, minWidth: 140 }}>
      <Button
        label={control.label}
        icon={control.icon}
        fullWidth
        disabled={!control.allowed}
        loading={control.pending}
        onPress={control.toggle}
      />
    </View>
  );
}

/** Pause and Mute side by side, or one under the other where large text needs it. */
export function BotControlButtons(props: { readonly entry: EnvironmentBot }) {
  const { mute, pause } = useBotControls(props.entry);
  return (
    <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>
      <ControlButton control={pause} />
      <ControlButton control={mute} />
    </View>
  );
}
