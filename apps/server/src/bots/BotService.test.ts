import { BotId } from "@t3tools/contracts";
import { expect, it } from "@effect/vitest";

import {
  BOT_MESSAGES_PER_BOT_PER_HOUR,
  BOT_MESSAGES_PER_PAIR_PER_HOUR,
  botMessageRefusal,
} from "./BotService.ts";

const alice = BotId.make("bot-alice");
const bob = BotId.make("bot-bob");

it.each([
  { to: bob, pairCount: 0, receivedCount: 0, refused: false },
  { to: alice, pairCount: 0, receivedCount: 0, refused: true },
  // Two bots answering each other stop at the pair cap.
  { to: bob, pairCount: BOT_MESSAGES_PER_PAIR_PER_HOUR, receivedCount: 0, refused: true },
  // Many bots messaging one bot stop at its cap.
  { to: bob, pairCount: 0, receivedCount: BOT_MESSAGES_PER_BOT_PER_HOUR, refused: true },
])("bot message loop guard to $to: $pairCount from alice, $receivedCount in all", (row) => {
  const refusal = botMessageRefusal({
    fromBotId: alice,
    toBotId: row.to,
    pairCount: row.pairCount,
    receivedCount: row.receivedCount,
  });
  expect(refusal !== null).toBe(row.refused);
});
