import { describe, expect, it } from "vite-plus/test";

import { buildBotPersona } from "./botInstructions.ts";

const bot = {
  name: "Scout",
  instructions: "Watch the build.",
  antiJobs: "",
  folder: "/home/user/.t3/bots/bot-1",
  rememberWholeConversation: false,
  reasoningLimit: "xhigh" as const,
};

const talkLine = (persona: string) =>
  persona.split("\n").find((line) => line.startsWith("Talk like this:"));

describe("buildBotPersona voice", () => {
  it("says how the bot talks from its preset and the user's own words", () => {
    expect(talkLine(buildBotPersona({ ...bot, voice: { preset: "genz" } }))).toContain(
      "light slang (fr, ngl, lowkey, bet)",
    );
    expect(
      talkLine(buildBotPersona({ ...bot, voice: { preset: "warm", custom: "  calls me boss " } })),
    ).toBe("Talk like this: warm and friendly, kind without gushing. calls me boss");
  });

  it("adds no line for a bot without a voice", () => {
    expect(talkLine(buildBotPersona(bot))).toBeUndefined();
    expect(talkLine(buildBotPersona({ ...bot, voice: null }))).toBeUndefined();
  });
});
