import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";

import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useBotPet } from "./petSprites.ts";

/** A still pet for a bot shown outside its chat; a pet this app cannot load draws as a built-in. */
export function BotGuestAvatar(props: {
  readonly environmentId: EnvironmentId | null;
  readonly pet: string;
  readonly size: number;
}) {
  const pet = useBotPet(props.environmentId, props.pet);
  return <BotPetAvatar pet={pet} state="idle" size={props.size} motion="still" />;
}
