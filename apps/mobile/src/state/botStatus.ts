import { createBotStatusAtoms } from "@t3tools/client-runtime/state/bot-status";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";

import { environmentBots } from "./bots";
import { useEnvironmentServerConfig } from "./entities";
import { environmentPresentations } from "./presentation";
import { environmentThreadShells } from "./threads";

export const botStatuses = createBotStatusAtoms({
  environmentBotsAtom: environmentBots.environmentBotsAtom,
  threadShellAtom: environmentThreadShells.quietThreadShellAtom,
  connectionStateAtom: environmentPresentations.connectionPhaseAtom,
});

/** Whether this machine can undo an answered card, run a failed run again and keep quiet hours. */
export function useBotCare(environmentId: EnvironmentId | null): boolean {
  return useEnvironmentServerConfig(environmentId)?.environment.capabilities.botCare === true;
}
