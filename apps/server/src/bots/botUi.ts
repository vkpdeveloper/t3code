import { BOT_UI_ACTION_DATA_MAX_CHARS, type BotUiActionInput } from "@t3tools/contracts";

// A page can press its own buttons from a script, so presses are limited per bot: a short burst,
// and a ceiling per hour that keeps a looping page from spending the bot's runs.
export const BOT_UI_ACTIONS_PER_MINUTE = 5;
export const BOT_UI_ACTIONS_PER_HOUR = 30;

/** Why a UI action must not wake the bot, or null; counts cover the bot's UI runs. */
export function botUiActionRefusal(input: {
  readonly dataChars: number;
  readonly lastMinute: number;
  readonly lastHour: number;
}): string | null {
  if (input.dataChars > BOT_UI_ACTION_DATA_MAX_CHARS)
    return `The action's data is over ${BOT_UI_ACTION_DATA_MAX_CHARS} characters.`;
  if (input.lastMinute >= BOT_UI_ACTIONS_PER_MINUTE)
    return "Too many presses in the last minute. Wait a moment.";
  if (input.lastHour >= BOT_UI_ACTIONS_PER_HOUR)
    return "The page sent too many actions this hour. Try again later.";
  return null;
}

/** The action's data as the bot reads it; already decoded as JSON, so it serializes. */
export function botUiActionData(data: BotUiActionInput["data"]): string | null {
  return data === undefined ? null : JSON.stringify(data, null, 2);
}

/** The prompt a UI action delivers; the user never sees it, only the bot's reply. */
export function botUiActionPrompt(action: string, data: string | null): string {
  return [
    "[T3 Code: the user used your page (ui/index.html). This is a press in that page, not a typed message.]",
    `Action: ${action}`,
    ...(data === null ? [] : ["Data:", "```json", data, "```"]),
  ].join("\n");
}
