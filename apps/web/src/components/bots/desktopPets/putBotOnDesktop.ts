import type { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";

import { updateClientSettings } from "../../../hooks/useSettings";

/** Makes this bot the one pet on the desktop, showing the pet if it was hidden. */
export function putBotOnDesktop(environmentId: EnvironmentId, botId: BotId): Promise<void> {
  return updateClientSettings({
    desktopPetsEnabled: true,
    desktopPetKey: `${environmentId}:${botId}`,
  });
}
