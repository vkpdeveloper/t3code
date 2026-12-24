import type { BotOkCard } from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";
import { useRootContext, View, type ViewRef } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useSafeArea } from "../../ui/safeArea.ts";
import { Button } from "../../ui/Button.tsx";
import type { WaitingCards } from "./waitingCards.ts";

/** Over the composer while a card waits out of view: goes to the newest one. */
export function BotWaitingCardButton(props: {
  readonly cards: ReadonlyArray<BotOkCard>;
  readonly waitingCards: WaitingCards;
  readonly onJump: () => void;
}) {
  const { onJump, waitingCards } = props;
  const newest = props.cards.findLast((card) => card.status === "pending");
  return newest === undefined ? null : (
    <OutOfViewButton
      key={newest.id}
      cardId={newest.id}
      waitingCards={waitingCards}
      onJump={onJump}
    />
  );
}

function OutOfViewButton(props: {
  readonly cardId: string;
  readonly waitingCards: WaitingCards;
  readonly onJump: () => void;
}) {
  const { cardId, onJump, waitingCards } = props;
  const m = useMessages();
  const { top } = useSafeArea("top");
  const { view: page } = useRootContext();
  const edgeRef = useRef<ViewRef | null>(null);
  const [hidden, setHidden] = useState(true);
  useEffect(() => {
    const check = () => {
      const edge = edgeRef.current;
      if (edge !== null) {
        // On Android the page starts under the header, which its safe area leaves out.
        const pageTop = page.getFrameInWindow().y + top;
        setHidden(waitingCards.inView(cardId, pageTop, edge.getFrameInWindow().y));
      }
    };
    const unsubscribe = waitingCards.subscribe(check);
    waitingCards.moved();
    return unsubscribe;
  }, [cardId, page, top, waitingCards]);
  return (
    <View ref={edgeRef} layout={{ alignItems: "center" }}>
      {hidden ? null : (
        <View>
          <Button
            label={m(msg("Needs your OK"))}
            tone="primary"
            icon="arrow.up"
            onPress={() => {
              onJump();
              waitingCards.jump(cardId);
            }}
          />
        </View>
      )}
    </View>
  );
}
