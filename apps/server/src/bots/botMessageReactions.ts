/** Emoji reactions on messages in a bot's own thread: what counts as one and when it wakes the bot. */

/** How much of the reacted message the bot reads back, in characters. */
export const REACTION_EXCERPT_MAX_CHARS = 120;
/** How long the user's reactions gather before they wake the bot once. */
export const REACTION_WAKE_BATCH_MS = 30_000;

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const PICTOGRAPHIC = /\p{Extended_Pictographic}|\p{Regional_Indicator}|\u{20E3}/u;
// Skin tones and the emoji presentation selector do not change what the reaction says.
const EMOJI_MODIFIERS = /[\u{1F3FB}-\u{1F3FF}]|\u{FE0F}/gu;

/** One emoji, such as 👍, 👍🏽, ❤️, 🇸🇪 or 1️⃣: a single grapheme that draws as an emoji. */
export function isSingleEmoji(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed === "" || !PICTOGRAPHIC.test(trimmed)) return false;
  let count = 0;
  for (const _ of graphemes.segment(trimmed)) {
    count += 1;
    if (count > 1) return false;
  }
  return true;
}

// Reactions that only say "thanks" or "got it": recorded, but they never wake the bot.
const ACKNOWLEDGEMENTS = new Set(["👍", "❤", "🙏", "👏", "😂", "🔥", "✅"]);

const isAcknowledgement = (emoji: string) =>
  ACKNOWLEDGEMENTS.has(emoji.replaceAll(EMOJI_MODIFIERS, ""));

// Reactions that thank the bot, which cheer its pet up.
const THANKS = new Set(["👍", "❤", "🙏", "👏", "🥰", "😍", "💯", "🙌"]);

export const isThanksEmoji = (emoji: string) => THANKS.has(emoji.replaceAll(EMOJI_MODIFIERS, ""));

const THANK_YOU = /\b(?:thanks|thank you|thank u|thx|ty|tysm|cheers|appreciate it)\b/iu;

/** A short message from the user that thanks the bot, not a request that happens to say thanks. */
export const saysThanks = (text: string) => text.length <= 200 && THANK_YOU.test(text);

// "Merge it?" asks; a URL's "?q=" does not.
const asksQuestion = (text: string) => /\?(?:\s|$)/u.test(text);

/** Whether the user's emoji on the bot's message is worth a turn: anything but a plain thanks, or any answer to a question. */
export function reactionWakesBot(emoji: string, messageText: string): boolean {
  return !isAcknowledgement(emoji) || asksQuestion(messageText);
}

const clip = (text: string, maxChars: number) => {
  const chars = Array.from(text);
  return chars.length <= maxChars ? text : `${chars.slice(0, maxChars).join("")}…`;
};

/** The start of a message on one line, as the bot reads it back. */
export function reactionExcerpt(text: string): string {
  return clip(text.replaceAll(/\s+/g, " ").trim(), REACTION_EXCERPT_MAX_CHARS);
}

export interface UserReaction {
  readonly emoji: string;
  readonly excerpt: string;
}

/** The hidden prompt that wakes a bot with the user's reactions, which need no reply. */
export function reactionWakeText(reactions: ReadonlyArray<UserReaction>): string {
  const lines = reactions.map(
    ({ emoji, excerpt }) => `The user reacted ${emoji} to your message: "${excerpt}"`,
  );
  return [
    ...lines,
    "Reply only if it needs one, in a few words; otherwise call `bot_stay_quiet`.",
  ].join("\n");
}

/** How many of the user's latest reactions ride with the bot's next turns. */
export const BOT_REACTIONS_IN_CONTEXT = 5;
// Shorter than a wake's excerpt: this rides in the memory entry, which Codex caps.
const CONTEXT_EXCERPT_MAX_CHARS = 60;

/** The user's latest reactions for the bot's next turn; empty when there are none. */
export function buildBotReactions(reactions: ReadonlyArray<UserReaction>): string {
  if (reactions.length === 0) return "";
  const listed = reactions
    .map(({ emoji, excerpt }) => `${emoji} on "${clip(excerpt, CONTEXT_EXCERPT_MAX_CHARS)}"`)
    .join("; ");
  return `<bot_reactions>\nThe user's latest reactions to your messages, newest first: ${listed}.\n</bot_reactions>`;
}

// Reactions that say the user did not want the message.
const DISLIKES = new Set([
  "👎",
  "😠",
  "😡",
  "🤬",
  "🙄",
  "😒",
  "😑",
  "😴",
  "🥱",
  "💤",
  "🛑",
  "❌",
  "🚫",
  "🤢",
  "🤮",
  "😤",
  "🔕",
  "🙅",
]);

/** Whether the user's emoji says they did not want the message, such as 👎 or 🙄. */
export const isDislikeReaction = (emoji: string) =>
  DISLIKES.has(emoji.replaceAll(EMOJI_MODIFIERS, ""));
