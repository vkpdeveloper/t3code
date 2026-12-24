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

import { appAtomRegistry } from "../../rpc/atomRegistry";
import { useCanUndoBotOk } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { formatShortTimestamp } from "../../timestampFormat";
import { revealTimelineRow } from "../chat/timelineRowReveal";
import { scheduleLabel } from "../settings/scheduledTasksSettings.logic";
import { Button, InlineButton } from "../ui/button";
import { stackedThreadToast, toastManager } from "../ui/toast";
import { toastBotFailure } from "./botFailureToast";
import { useBotShowWork } from "./botShowWork";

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

/** Goes to a row of the bot's chat, such as a card or a reply, from wherever else it is named. */
export function useRevealInBotChat(threadRef: ScopedThreadRef) {
  const gt = useGT();
  const [showWork, setShowWork] = useBotShowWork(threadRef);
  return (rowId: string) => {
    const reveal = () => {
      if (revealTimelineRow(rowId)) return;
      toastManager.add(
        stackedThreadToast({ type: "info", title: gt`It is further back in the chat` }),
      );
    };
    if (!showWork) {
      reveal();
      return;
    }
    // The chat takes a frame to replace the full timeline.
    setShowWork(false);
    requestAnimationFrame(() => requestAnimationFrame(reveal));
  };
}

/** The cards whose buttons are on screen, so the chat can point at one that is not. */
const shownOkCardsAtom = Atom.make<ReadonlySet<string>>(new Set<string>()).pipe(Atom.keepAlive);

function setOkCardShown(cardId: string, shown: boolean) {
  appAtomRegistry.update(shownOkCardsAtom, (current) => {
    if (current.has(cardId) === shown) return current;
    const next = new Set(current);
    if (shown) next.add(cardId);
    else next.delete(cardId);
    return next;
  });
}

function watchOkCard(cardId: string) {
  return (node: HTMLElement | null) => {
    if (node === null) return;
    const observer = new IntersectionObserver((entries) => {
      setOkCardShown(cardId, entries.at(-1)?.isIntersecting === true);
    });
    observer.observe(node);
    return () => {
      observer.disconnect();
      setOkCardShown(cardId, false);
    };
  };
}

/** The oldest card that waits for an answer while none that waits is on screen. */
export function useOffscreenBotOk(threadRef: ScopedThreadRef | null): BotOkCard | null {
  const pending = useBotOkCards(threadRef).filter((card) => card.answeredAt === null);
  const shown = useAtomValue(shownOkCardsAtom);
  return pending.some((card) => shown.has(card.id)) ? null : (pending[0] ?? null);
}

/** Do it and Not now, the same wherever a waiting card shows. Nothing for who may not answer. */
export function BotOkAnswerButtons(props: {
  readonly environmentId: EnvironmentId;
  readonly card: Pick<BotOkCard, "id" | "botId">;
  readonly size: "sm" | "xs";
}) {
  const { card, environmentId, size } = props;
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
  if (!canAnswer) return null;
  return (
    <div className="flex flex-wrap gap-2">
      <Button
        size={size}
        className={size === "sm" ? "min-w-24" : undefined}
        disabled={answering}
        onClick={() => void answer(true)}
      >
        {gt`Do it`}
      </Button>
      <Button size={size} variant="outline" disabled={answering} onClick={() => void answer(false)}>
        {gt`Not now`}
      </Button>
    </div>
  );
}

function UndoDeclined({
  environmentId,
  card,
}: {
  readonly environmentId: EnvironmentId;
  readonly card: BotOkCard;
}) {
  const gt = useGT();
  const m = useMessages();
  const canUndo = useCanUndoBotOk(environmentId);
  const undoOk = useAtomCommand(serverEnvironment.undoBotOk);
  const [undoing, setUndoing] = useState(false);
  if (!canUndo) return null;
  const undo = async () => {
    setUndoing(true);
    const result = await undoOk({ environmentId, input: { botId: card.botId, cardId: card.id } });
    setUndoing(false);
    toastBotFailure(gt`Could not undo it`, result, m);
  };
  return (
    <InlineButton
      touchTarget="padded"
      disabled={undoing}
      aria-label={gt`Undo not now for ${{ title: card.title }}`}
      onClick={() => void undo()}
    >
      {gt({ context: "takes back the answer Not now" })`Undo`}
    </InlineButton>
  );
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
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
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
          {card.status === "declined" ? (
            <UndoDeclined environmentId={environmentId} card={card} />
          ) : null}
        </p>
      ) : canAnswer ? (
        <div className="mt-3" ref={watchOkCard(card.id)}>
          <BotOkAnswerButtons environmentId={environmentId} card={card} size="sm" />
        </div>
      ) : (
        <p className="mt-2 text-muted-foreground text-xs" ref={watchOkCard(card.id)}>
          {gt({ context: "a bot's status" })`Needs you`}
        </p>
      )}
    </div>
  );
}
