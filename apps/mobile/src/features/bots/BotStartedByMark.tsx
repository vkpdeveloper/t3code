import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT } from "gt-react-native";
import { View } from "react-native";

import { type EnvironmentBot, useBotSessionOwner, useBotWatcher } from "../../state/bots";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petSprites";

/** The still pet of the bot watching or that started this thread, inline before a row's title. */
export function BotStartedByMark(props: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly size: number;
}) {
  const ref = scopeThreadRef(props.environmentId, props.threadId);
  const watcher = useBotWatcher(ref);
  const owner = useBotSessionOwner(ref);
  if (watcher !== null) return <OwnerPet owner={watcher} watching size={props.size} />;
  if (owner === null) return null;
  return <OwnerPet owner={owner} watching={false} size={props.size} />;
}

function OwnerPet(props: {
  readonly owner: EnvironmentBot;
  readonly watching: boolean;
  readonly size: number;
}) {
  const gt = useGT();
  const pet = useBotPet(props.owner.environmentId, props.owner.bot.pet);
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={
        props.watching
          ? gt`${{ name: props.owner.bot.name }} is watching`
          : gt`Started by ${{ name: props.owner.bot.name }}`
      }
      style={{ width: props.size + 4, height: props.size }}
    >
      <BotPetAvatar pet={pet} state="idle" size={props.size} motion="still" />
    </View>
  );
}
