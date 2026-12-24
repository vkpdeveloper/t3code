import { useViewabilityAmount } from "@legendapp/list/react-native";
import { useAtomValue } from "@effect/atom-react";
import { type EnvironmentId, MessageId, type ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import * as Option from "effect/Option";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react-native";
import { useCallback, useEffect, useState } from "react";
import { Pressable, View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import * as Haptics from "../../lib/haptics";
import { appAtomRegistry } from "../../state/atom-registry";
import { useBotCare } from "../../state/botStatus";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { MessageFlash } from "./botChat";
import { alertBotFailure } from "./botFailureAlert";
import { formatBotDate, useBotTimeLabel } from "./botTime";

const NO_CARDS: ReadonlyArray<BotOkCard> = [];
const noCardsAtom = Atom.make(AsyncResult.success({ cards: NO_CARDS }));

/** The bot thread's "needs your OK" cards, oldest first; none outside a bot's chat. */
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

const OK_ROW = "bot-ok:";
/** The row a card is in its bot's chat, to jump to as to a message. */
export const botOkRowId = (cardId: string) => MessageId.make(`${OK_ROW}${cardId}`);
export const isBotOkRowId = (rowId: string) => rowId.startsWith(OK_ROW);

// A stored wall time names no date or zone, so it is formatted in UTC where nothing shifts it.
function useRoutineLabel(routine: NonNullable<BotOkCard["routine"]>): string {
  const gt = useGT();
  const locale = useFormattingLocale();
  const [hours, minutes] = routine.timeOfDay.split(":").map(Number);
  const time = formatBotDate(
    "time",
    locale,
    new Date(Date.UTC(2000, 0, 1, hours ?? 9, minutes ?? 0)),
    "UTC",
  );
  const weekdays = [...new Set(routine.weekdays ?? [])].sort((a, b) => a - b);
  if (weekdays.length === 0 || weekdays.length === 7) return gt`Every day at ${{ time }}`;
  // 2024-01-07 was a Sunday.
  const days = weekdays.map((day) =>
    formatBotDate("shortWeekday", locale, new Date(Date.UTC(2024, 0, 7 + day)), "UTC"),
  );
  return gt`${{ days: days.join(", ") }} at ${{ time }}`;
}

function BotOkRoutineLine(props: { readonly routine: NonNullable<BotOkCard["routine"]> }) {
  const label = useRoutineLabel(props.routine);
  return <Text className="mt-0.5 text-sm text-foreground-secondary">{label}</Text>;
}

/** What the bot prepared, and the two answers to it. */
function BotOkCardContent(props: {
  readonly environmentId: EnvironmentId;
  readonly card: BotOkCard;
  /** Opens what the action is about; absent draws no link. */
  readonly onOpenLink?: (href: string) => void;
  /** Lines of detail before it is cut; all of it by default. */
  readonly detailLines?: number;
}) {
  const { card, onOpenLink } = props;
  const gt = useGT();
  const { link } = card;
  return (
    <>
      <Text className="text-base font-t3-semibold text-foreground">{card.title}</Text>
      {card.routine === undefined ? null : <BotOkRoutineLine routine={card.routine} />}
      {card.detail === undefined ? null : (
        <Text className="mt-1 text-sm text-foreground" numberOfLines={props.detailLines}>
          {card.detail}
        </Text>
      )}
      {link === undefined || onOpenLink === undefined ? null : (
        <Pressable
          accessibilityRole="link"
          onPress={() => onOpenLink(link)}
          className="-mb-2 min-h-11 min-w-11 justify-center self-start active:opacity-60"
        >
          <Text className="text-sm text-primary-text">
            {gt({ context: "verb, opens a link" })`Open`}
          </Text>
        </Pressable>
      )}
      {card.status === "pending" ? (
        <BotOkButtons environmentId={props.environmentId} card={card} />
      ) : (
        <BotOkOutcome environmentId={props.environmentId} card={card} />
      )}
    </>
  );
}

function BotOkButtons(props: { readonly environmentId: EnvironmentId; readonly card: BotOkCard }) {
  const { card, environmentId } = props;
  const gt = useGT();
  const m = useMessages();
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
  const answerOk = useAtomCommand(serverEnvironment.answerBotOk, "bot answer ok");
  // The answer on its way, so its button spins and the other waits.
  const [answering, setAnswering] = useState<"approve" | "decline" | null>(null);
  const answer = async (approve: boolean) => {
    void Haptics.impactAsync(
      approve ? Haptics.ImpactFeedbackStyle.Medium : Haptics.ImpactFeedbackStyle.Light,
    );
    setAnswering(approve ? "approve" : "decline");
    const result = await answerOk({
      environmentId,
      input: { botId: card.botId, cardId: card.id, approve },
    });
    setAnswering(null);
    alertBotFailure(approve ? gt`Could not do it` : gt`Could not answer`, result, m);
  };
  if (!canAnswer) {
    return <Text className="mt-2 text-xs text-foreground-secondary">{gt`Waiting for an OK`}</Text>;
  }
  return (
    <View className="mt-3.5 flex-row gap-2">
      <View className="flex-[3]">
        <Button
          label={gt`Do it`}
          tone="primary"
          size="large"
          fullWidth
          loading={answering === "approve"}
          disabled={answering !== null}
          onPress={() => void answer(true)}
        />
      </View>
      <View className="flex-[2]">
        <Button
          label={gt`Not now`}
          size="large"
          fullWidth
          loading={answering === "decline"}
          disabled={answering !== null}
          onPress={() => void answer(false)}
        />
      </View>
    </View>
  );
}

function BotOkOutcome(props: { readonly environmentId: EnvironmentId; readonly card: BotOkCard }) {
  const { card, environmentId } = props;
  const gt = useGT();
  const m = useMessages();
  const timeLabel = useBotTimeLabel();
  const care = useBotCare(environmentId);
  const permitted = useAtomValue(serverEnvironment.undoBotOk.permissionAtom(environmentId));
  const undoOk = useAtomCommand(serverEnvironment.undoBotOk, "bot undo ok");
  const [undoing, setUndoing] = useState(false);
  const time = card.answeredAt === null ? "" : timeLabel(card.answeredAt);
  const undo = async () => {
    setUndoing(true);
    const result = await undoOk({ environmentId, input: { botId: card.botId, cardId: card.id } });
    setUndoing(false);
    alertBotFailure(gt`Could not undo`, result, m);
  };
  return (
    <View className="mt-2 flex-row items-center gap-3">
      <Text className="shrink text-xs tabular-nums text-foreground-secondary">
        {card.status === "declined"
          ? gt`You said not now · ${{ time }}`
          : card.routine === undefined
            ? gt`You approved · ${{ time }}`
            : gt`Routine made · ${{ time }}`}
      </Text>
      {card.status === "declined" && care && permitted ? (
        <Pressable
          accessibilityRole="button"
          accessibilityState={{ disabled: undoing }}
          disabled={undoing}
          onPress={() => void undo()}
          className="-my-3 min-h-11 min-w-11 items-center justify-center active:opacity-60"
        >
          <Text className="text-sm font-t3-medium text-primary-text">{gt`Undo`}</Text>
        </Pressable>
      ) : null}
    </View>
  );
}

/** The cards on screen in the open chat, by id. */
const cardsInViewAtom = Atom.make<ReadonlySet<string>>(new Set<string>()).pipe(
  Atom.keepAlive,
  Atom.withLabel("mobile-bot-ok-cards-in-view"),
);

function setCardInView(cardId: string, inView: boolean) {
  const current = appAtomRegistry.get(cardsInViewAtom);
  if (current.has(cardId) === inView) return;
  const next = new Set(current);
  if (inView) next.add(cardId);
  else next.delete(cardId);
  appAtomRegistry.set(cardsInViewAtom, next);
}

/** Less of a card than this in view does not count as seen. */
const CARD_SEEN_HEIGHT = 32;
/** Long enough for the list to draw its rows. */
const CARD_HIDDEN_MS = 400;

/** The oldest card that waits for an answer while none of them is on screen. */
export function useWaitingCardOffScreen(cards: ReadonlyArray<BotOkCard>): BotOkCard | null {
  const inView = useAtomValue(cardsInViewAtom);
  const waiting = cards.filter((card) => card.status === "pending");
  const hidden = waiting.some((card) => inView.has(card.id)) ? null : (waiting[0] ?? null);
  const hiddenId = hidden?.id ?? null;
  const [shownId, setShownId] = useState<string | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- waits for the native list to report which cards it shows, so the button does not flash as the chat opens
  useEffect(() => {
    if (hiddenId === null) return;
    const timer = setTimeout(() => setShownId(hiddenId), CARD_HIDDEN_MS);
    return () => clearTimeout(timer);
  }, [hiddenId]);
  return hidden !== null && shownId === hidden.id ? hidden : null;
}

/** A card among the messages of its bot's chat. */
export function BotOkCardBubble(props: {
  readonly environmentId: EnvironmentId;
  readonly card: BotOkCard;
  readonly flashing: boolean;
  readonly onOpenLink: (href: string) => void;
}) {
  const { card } = props;
  const cardId = card.id;
  useViewabilityAmount(
    useCallback((token) => setCardInView(cardId, token.sizeVisible >= CARD_SEEN_HEIGHT), [cardId]),
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a row the native list drops reports nothing, so it counts as out of view
  useEffect(() => () => setCardInView(cardId, false), [cardId]);
  return (
    <View className="mb-5 px-1">
      <View className="w-[85%] max-w-[420px] self-start">
        {props.flashing ? <MessageFlash /> : null}
        <BotOkCardBox
          environmentId={props.environmentId}
          card={card}
          onOpenLink={props.onOpenLink}
        />
      </View>
    </View>
  );
}

/** A card outside the chat, as wide as its page. */
export function BotOkCardBox(props: Parameters<typeof BotOkCardContent>[0]) {
  return (
    <View className="w-full rounded-[20px] border-continuous border border-border bg-card px-4 py-3.5">
      <BotOkCardContent {...props} />
    </View>
  );
}
