import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";

import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

/** A still pet for a bot shown outside its chat; a pet this client cannot load draws as a built-in. */
export function BotGuestAvatar(props: {
  readonly environmentId: EnvironmentId | null;
  readonly pet: string;
  readonly size: number;
  readonly className?: string;
}) {
  const pet = useBotPet(props.environmentId, props.pet);
  return (
    <BotPetAvatar
      pet={pet}
      state="idle"
      size={props.size}
      {...(props.className === undefined ? {} : { className: props.className })}
    />
  );
}
