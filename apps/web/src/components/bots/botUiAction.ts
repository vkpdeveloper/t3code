import { BOT_UI_ACTION_DATA_MAX_CHARS, BotUiActionInput } from "@t3tools/contracts";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";

/** What a bot's page posts to wake the bot: `{ type: "t3-bot-action", action, data? }`. */
const BotUiActionMessage = Schema.Struct({
  type: Schema.Literal("t3-bot-action"),
  action: BotUiActionInput.fields.action,
  data: BotUiActionInput.fields.data,
});
const decodeBotUiActionMessage = Schema.decodeUnknownOption(BotUiActionMessage);

/**
 * The action a page message asks for, or null for any other message. The page is agent-written,
 * so anything off-shape or over the size cap is dropped here; the server checks again.
 */
export function readBotUiAction(
  message: unknown,
): Pick<BotUiActionInput, "action" | "data"> | null {
  const decoded = Option.getOrNull(decodeBotUiActionMessage(message));
  if (decoded === null) return null;
  if (decoded.data === undefined) return { action: decoded.action };
  if (JSON.stringify(decoded.data, null, 2).length > BOT_UI_ACTION_DATA_MAX_CHARS) return null;
  return { action: decoded.action, data: decoded.data };
}
