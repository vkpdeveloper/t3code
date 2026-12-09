import { BOT_UI_ACTION_DATA_MAX_CHARS, BotId } from "@t3tools/contracts";
import { expect, it } from "@effect/vitest";

import {
  BOT_MESSAGES_PER_BOT_PER_HOUR,
  BOT_MESSAGES_PER_PAIR_PER_HOUR,
  botMessageRefusal,
} from "./BotService.ts";
import { BOT_UI_ACTIONS_PER_HOUR, BOT_UI_ACTIONS_PER_MINUTE, botUiActionRefusal } from "./botUi.ts";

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

it.each([
  { dataChars: 0, lastMinute: 0, lastHour: 0, refused: false },
  { dataChars: BOT_UI_ACTION_DATA_MAX_CHARS + 1, lastMinute: 0, lastHour: 0, refused: true },
  // A page pressing its own buttons stops at the burst, then at the hourly ceiling.
  { dataChars: 0, lastMinute: BOT_UI_ACTIONS_PER_MINUTE, lastHour: 0, refused: true },
  { dataChars: 0, lastMinute: 0, lastHour: BOT_UI_ACTIONS_PER_HOUR, refused: true },
])("page action limits: $dataChars chars, $lastMinute this minute, $lastHour this hour", (row) => {
  expect(botUiActionRefusal(row) !== null).toBe(row.refused);
});
