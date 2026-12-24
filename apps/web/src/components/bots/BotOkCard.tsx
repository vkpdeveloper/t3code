import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import type { TimestampFormat } from "@t3tools/contracts/settings";
import * as Option from "effect/Option";
import { useGT, useMessages } from "gt-react";
import { CheckIcon, RepeatIcon } from "~/lib/icons";
import { type ReactNode, useState } from "react";

import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { formatShortTimestamp } from "../../timestampFormat";
import { scheduleLabel } from "../settings/scheduledTasksSettings.logic";
import { Button } from "../ui/button";
import { toastBotFailure } from "./botFailureToast";

const NO_CARDS: ReadonlyArray<BotOkCard> = [];
const noCardsAtom = Atom.make(AsyncResult.success({ cards: NO_CARDS }));

/** The bot thread's "needs your OK" cards, oldest first; none for any other thread. */
export function useBotOkCards(threadRef: ScopedThreadRef | null): ReadonlyArray<BotOkCard> {
  const result = useAtomValue(
    threadRef === null
      ? noCardsAtom
      : serverEnvironment.botOkCards({
          environmentId: threadRef.environmentId,
          input: { threadId: threadRef.threadId },
        }),
  );
  return Option.match(AsyncResult.value(result), {
    onNone: () => NO_CARDS,
    onSome: (value) => value.cards,
  });
}

/** An action the bot prepared: one tap to do it or not, then how the user answered. */
export function BotOkCardView(props: {
  readonly environmentId: EnvironmentId;
  readonly card: BotOkCard;
  readonly timestampFormat: TimestampFormat;
  /** Its detail and link, drawn as the chat draws text. */
  readonly body: ReactNode;
}) {
  const { card, environmentId } = props;
  const gt = useGT();
  const m = useMessages();
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
  const answerOk = useAtomCommand(serverEnvironment.answerBotOk);
  const [answering, setAnswering] = useState(false);
  const answer = async (approve: boolean) => {
    setAnswering(true);
    const result = await answerOk({
      environmentId,
      input: { botId: card.botId, cardId: card.id, approve },
    });
    setAnswering(false);
    toastBotFailure(approve ? gt`Could not do it` : gt`Could not answer`, result, m);
  };
  const time =
    card.answeredAt === null ? "" : formatShortTimestamp(card.answeredAt, props.timestampFormat);
  const outcome =
    card.status === "approved"
      ? card.routine === undefined
        ? gt`You approved · ${{ time }}`
        : gt`Routine made · ${{ time }}`
      : card.status === "declined"
        ? gt`You said not now · ${{ time }}`
        : null;
  return (
    <div
      className="min-w-0 max-w-[85%] rounded-2xl border border-border/70 bg-foreground/[0.04] px-3.5 py-3 text-foreground dark:bg-foreground/[0.07]"
      data-bot-ok-card={card.status}
    >
      <p className="font-medium">{card.title}</p>
      {card.routine === undefined ? null : (
        <p className="mt-0.5 flex items-center gap-1.5 text-muted-foreground text-sm">
          <RepeatIcon className="size-3.5 shrink-0" aria-hidden />
          {scheduleLabel(
            {
              type: "fixed_time",
              timeOfDay: card.routine.timeOfDay,
              ...(card.routine.weekdays === undefined ? {} : { weekdays: card.routine.weekdays }),
            },
            props.timestampFormat,
          )}
        </p>
      )}
      {props.body === null ? null : <div className="mt-1 text-sm">{props.body}</div>}
      {outcome !== null ? (
        <p className="mt-2 flex items-center gap-1.5 text-muted-foreground text-xs tabular-nums">
          {card.status === "approved" ? (
            <CheckIcon className="size-3.5 shrink-0" aria-hidden />
          ) : null}
          {outcome}
        </p>
      ) : canAnswer ? (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button size="sm" disabled={answering} onClick={() => void answer(true)}>
            {gt`Do it`}
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={answering}
            onClick={() => void answer(false)}
          >
            {gt`Not now`}
          </Button>
        </div>
      ) : (
        <p className="mt-2 text-muted-foreground text-xs">{gt`Waiting for an OK`}</p>
      )}
    </div>
  );
}
