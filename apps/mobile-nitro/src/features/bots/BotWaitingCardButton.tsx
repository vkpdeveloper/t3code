import type { BotOkCard } from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";
import { View, type ViewRef } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useSafeArea } from "../../ui/safeArea.ts";
import { Button } from "../../ui/Button.tsx";
import type { WaitingCards } from "./waitingCards.ts";

/** Over the composer while a card waits out of view: goes to the newest one. */
export function BotWaitingCardButton(props: {
  readonly cards: ReadonlyArray<BotOkCard>;
  readonly waitingCards: WaitingCards;
}) {
  const { waitingCards } = props;
  const newest = props.cards.findLast((card) => card.status === "pending");
  return newest === undefined ? null : (
    <OutOfViewButton key={newest.id} cardId={newest.id} waitingCards={waitingCards} />
  );
}

function OutOfViewButton(props: { readonly cardId: string; readonly waitingCards: WaitingCards }) {
  const { cardId, waitingCards } = props;
  const m = useMessages();
  const { top } = useSafeArea("top");
  const edgeRef = useRef<ViewRef | null>(null);
  const [hidden, setHidden] = useState(true);
  useEffect(() => {
    const check = () => {
      const edge = edgeRef.current;
      if (edge !== null) {
        setHidden(waitingCards.inView(cardId, top, edge.getFrameInWindow().y));
      }
    };
    const unsubscribe = waitingCards.subscribe(check);
    waitingCards.moved();
    return unsubscribe;
  }, [cardId, top, waitingCards]);
  return (
    <View ref={edgeRef} layout={{ alignItems: "center" }}>
      {hidden ? null : (
        <Button
          label={m(msg("Needs your OK"))}
          tone="primary"
          icon="arrow.up"
          onPress={() => waitingCards.jump(cardId)}
        />
      )}
    </View>
  );
}
