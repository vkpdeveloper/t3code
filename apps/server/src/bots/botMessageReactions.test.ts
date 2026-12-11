import { describe, expect, it } from "vite-plus/test";

import {
  isSingleEmoji,
  isThanksEmoji,
  reactionWakesBot,
  reactionWakeText,
  saysThanks,
} from "./botMessageReactions.ts";

describe("bot message reactions", () => {
  it("takes one emoji, with skin tones, flags and keycaps, and nothing else", () => {
    for (const emoji of ["👍", "👍🏽", "❤️", "🇸🇪", "1️⃣", "👨‍👩‍👧"]) {
      expect(isSingleEmoji(emoji)).toBe(true);
    }
    for (const text of ["", "ok", "👍👍", "a👍", "1"]) {
      expect(isSingleEmoji(text)).toBe(false);
    }
  });

  it("a plain thanks does not wake the bot unless its message asked something", () => {
    expect(reactionWakesBot("👍🏽", "Done, the build is green.")).toBe(false);
    expect(reactionWakesBot("❤️", "Fixed it: https://acme.dev/run?id=4")).toBe(false);
    expect(reactionWakesBot("👍", "Should I merge it?")).toBe(true);
    expect(reactionWakesBot("😮", "Done, the build is green.")).toBe(true);
  });

  it("wakes with one line per reaction and leaves the reply optional", () => {
    expect(reactionWakeText([{ emoji: "😮", excerpt: "Deleted 40 files." }])).toBe(
      'The user reacted 😮 to your message: "Deleted 40 files."\nReply only if it needs one, in a few words; otherwise call `bot_stay_quiet`.',
    );
  });

  it("counts thanks by emoji or a short thank-you, not a request that mentions thanks", () => {
    expect(["👍🏽", "❤️", "🙏"].every(isThanksEmoji)).toBe(true);
    expect(isThanksEmoji("😮")).toBe(false);
    expect(saysThanks("Thanks, that worked!")).toBe(true);
    expect(saysThanks("ty")).toBe(true);
    expect(saysThanks("Look at the thankyou page")).toBe(false);
    expect(saysThanks(`thanks, now ${"also fix the build ".repeat(20)}`)).toBe(false);
  });
});
