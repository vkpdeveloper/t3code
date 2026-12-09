import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts";
import { useGT } from "gt-react-native";
import { View } from "react-native";

import { type EnvironmentBot, useBotSessionOwner } from "../../state/bots";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petSprites";

/** The still pet of the bot that started this thread, set inline before a row's title. */
export function BotStartedByMark(props: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly size: number;
}) {
  const owner = useBotSessionOwner(scopeThreadRef(props.environmentId, props.threadId));
  if (owner === null) return null;
  return <OwnerPet owner={owner} size={props.size} />;
}

function OwnerPet(props: { readonly owner: EnvironmentBot; readonly size: number }) {
  const gt = useGT();
  const pet = useBotPet(props.owner.environmentId, props.owner.bot.pet);
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={gt`Started by ${{ name: props.owner.bot.name }}`}
      style={{ width: props.size + 4, height: props.size }}
    >
      <BotPetAvatar pet={pet} state="idle" size={props.size} motion="still" />
    </View>
  );
}
