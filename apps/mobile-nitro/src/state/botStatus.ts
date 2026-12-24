import { useAtomValue } from "@effect/atom-react";
import {
  type BotSessionState,
  createBotStatusAtoms,
} from "@t3tools/client-runtime/state/bot-status";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as Atom from "effect/reactivity/Atom";

import { environmentBots } from "./bots.ts";
import { environmentPresentations } from "./environments.ts";
import { serverEnvironment } from "./server.ts";
import { environmentThreadShells } from "./threads.ts";

export const botStatuses = createBotStatusAtoms({
  environmentBotsAtom: environmentBots.environmentBotsAtom,
  threadShellAtom: environmentThreadShells.quietThreadShellAtom,
  connectionStateAtom: environmentPresentations.connectionPhaseAtom,
});

const NO_SESSIONS: ReadonlyArray<BotSessionState> = [];
const noSessionsAtom = Atom.make(NO_SESSIONS);

// Changes only when a session ends, not with each step of one at work, so a chat's rows rest.
const endedSessionsAtom = Atom.family((key: string) => {
  let previous = NO_SESSIONS;
  return Atom.make((get) => {
    const next = get(botStatuses.sessionStatesAtom(key)).filter(
      (state) =>
        state.runEndedAt !== null && (state.status === "done" || state.status === "failed"),
    );
    if (
      next.length !== previous.length ||
      next.some(
        (state, index) =>
          state.ref.threadId !== previous[index]!.ref.threadId ||
          state.title !== previous[index]!.title ||
          state.status !== previous[index]!.status ||
          state.runEndedAt !== previous[index]!.runEndedAt,
      )
    ) {
      previous = next.length === 0 ? NO_SESSIONS : next;
    }
    return previous;
  }).pipe(Atom.withLabel(`nitro:bot-ended-sessions:${key}`));
});

/** A bot's sessions whose latest run is over; none for no bot. */
export const useEndedBotSessions = (key: string | null): ReadonlyArray<BotSessionState> =>
  useAtomValue(key === null ? noSessionsAtom : endedSessionsAtom(key));

/** Whether this machine can undo an answered card, run a failed run again and keep quiet hours. */
export const useBotCare = (environmentId: EnvironmentId): boolean =>
  useAtomValue(
    serverEnvironment.configValueAtom(environmentId),
    (config) => config?.environment.capabilities.botCare === true,
  );
