import { useAtomValue } from "@effect/atom-react";
import type { BotOkCard, EnvironmentId, ThreadId } from "@t3tools/contracts";
import * as Option from "effect/Option";
import { AsyncResult, Atom } from "effect/reactivity";

import { serverEnvironment } from "../../state/server.ts";

const NO_CARDS: ReadonlyArray<BotOkCard> = [];
const noCardsAtom = Atom.make(AsyncResult.success({ cards: NO_CARDS }));

/** The bot thread's "needs your OK" cards, oldest first; none while `threadId` is null. */
export function useBotOkCards(
  environmentId: EnvironmentId,
  threadId: ThreadId | null,
): ReadonlyArray<BotOkCard> {
  const result = useAtomValue(
    threadId === null
      ? noCardsAtom
      : serverEnvironment.botOkCards({ environmentId, input: { threadId } }),
  );
  return Option.match(AsyncResult.value(result), {
    onNone: () => NO_CARDS,
    onSome: (value) => value.cards,
  });
}
