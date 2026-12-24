import type { BotOkCard } from "@t3tools/contracts/bot";

/** "Needs your OK" cards: what the bot reads when the user answers one. */

/** How long a "Not now" keeps the bot from asking for the same thing again. */
export const OK_DECLINE_QUIET_HOURS = 24;

const sameAsk = (left: string, right: string) =>
  left.replaceAll(/\s+/g, " ").trim().toLowerCase() ===
  right.replaceAll(/\s+/g, " ").trim().toLowerCase();

export const wasDeclined = (title: string, declinedTitles: ReadonlyArray<string>) =>
  declinedTitles.some((declined) => sameAsk(declined, title));

/** The hidden prompt that wakes the bot once the user approves a card. */
export const okApprovedWakeText = (card: Pick<BotOkCard, "title">) =>
  `approved: ${card.title}\nThe user approved this on your card. Do what you prepared, then tell them briefly.`;

/** The user's recent "Not now"s for the bot's next turns; empty when there are none. */
export function buildBotDeclinedOks(titles: ReadonlyArray<string>): string {
  if (titles.length === 0) return "";
  const listed = titles.map((title) => `"${title}"`).join("; ");
  return `<bot_declined>\nThe user said not now to these today; do not ask again yet: ${listed}.\n</bot_declined>`;
}
