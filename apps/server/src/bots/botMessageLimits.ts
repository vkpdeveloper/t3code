/**
 * Every bot-to-bot hop is a paid model turn, so the server, not the prompt, ends exchanges:
 * an answer gets no message back, chains of bots asking bots stop at a small depth, and two
 * bots can only ask each other so often.
 */

/** Requests deep a chain may go: a bot asked by a bot asked by a bot. */
export const BOT_REQUEST_MAX_DEPTH = 3;
/** Requests two bots may send each other, either way, in one window. */
export const BOT_PAIR_REQUESTS_PER_WINDOW = 6;
export const BOT_PAIR_WINDOW_MS = 60 * 60_000;

/** Why a bot request must not go, or null. */
export function botRequestRefusal(input: {
  /** How deep the new request is: 1 when the sending run is no bot's doing. */
  readonly depth: number;
  /** The sending run handles the receiving bot's answer. */
  readonly repliesToAnswer: boolean;
  /** Requests the two bots sent each other, either way, in the last window. */
  readonly pairRequests: number;
}): string | null {
  if (input.repliesToAnswer)
    return "An answer gets no reply, so a bot cannot message the bot whose answer it is handling.";
  if (input.depth > BOT_REQUEST_MAX_DEPTH)
    return `Bots asking bots can go only ${BOT_REQUEST_MAX_DEPTH} requests deep.`;
  if (input.pairRequests >= BOT_PAIR_REQUESTS_PER_WINDOW)
    return `These two bots already sent each other ${BOT_PAIR_REQUESTS_PER_WINDOW} requests in the last hour.`;
  return null;
}
