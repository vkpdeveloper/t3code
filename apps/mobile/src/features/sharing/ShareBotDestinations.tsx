import { View } from "react-native";

import { NavigationRow } from "../../components/ui/NavigationRow";
import type { EnvironmentBot } from "../../state/bots";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { useBotPet } from "../bots/petSprites";

/** Bots that can take something shared into the app, listed in the share picker on Android. */
export function ShareBotDestinations(props: {
  readonly bots: ReadonlyArray<EnvironmentBot>;
  readonly disabled: boolean;
  readonly onChoose: (entry: EnvironmentBot) => void;
}) {
  return (
    <View collapsable={false} className="overflow-hidden rounded-[28px] bg-grouped-card">
      {props.bots.map((entry) => (
        <ShareBotRow
          key={`${entry.environmentId}:${entry.bot.id}`}
          entry={entry}
          disabled={props.disabled}
          onChoose={props.onChoose}
        />
      ))}
    </View>
  );
}

function ShareBotRow(props: {
  readonly entry: EnvironmentBot;
  readonly disabled: boolean;
  readonly onChoose: (entry: EnvironmentBot) => void;
}) {
  const pet = useBotPet(props.entry.environmentId, props.entry.bot.pet);
  return (
    <NavigationRow
      className="bg-grouped-card"
      title={props.entry.bot.name}
      disabled={props.disabled}
      onPress={() => props.onChoose(props.entry)}
      leading={<BotPetAvatar pet={pet} state="idle" size={28} motion="still" />}
    />
  );
}
