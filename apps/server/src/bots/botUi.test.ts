import { BOT_UI_ACTION_DATA_MAX_CHARS } from "@t3tools/contracts";
import { expect, it } from "@effect/vitest";

import { BOT_UI_ACTIONS_PER_HOUR, BOT_UI_ACTIONS_PER_MINUTE, botUiActionRefusal } from "./botUi.ts";

it.each([
  { dataChars: 0, lastMinute: 0, lastHour: 0, refused: false },
  { dataChars: BOT_UI_ACTION_DATA_MAX_CHARS + 1, lastMinute: 0, lastHour: 0, refused: true },
  // A page pressing its own buttons stops at the burst, then at the hourly ceiling.
  { dataChars: 0, lastMinute: BOT_UI_ACTIONS_PER_MINUTE, lastHour: 0, refused: true },
  { dataChars: 0, lastMinute: 0, lastHour: BOT_UI_ACTIONS_PER_HOUR, refused: true },
])("page action limits: $dataChars chars, $lastMinute this minute, $lastHour this hour", (row) => {
  expect(botUiActionRefusal(row) !== null).toBe(row.refused);
});
