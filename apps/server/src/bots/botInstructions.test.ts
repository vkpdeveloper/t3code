import { describe, expect, it } from "vite-plus/test";

import { BotMemoryNoteId } from "@t3tools/contracts/baseSchemas";

import { botMemoryChanges, buildBotMemory, buildBotPersona } from "./botInstructions.ts";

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

const note = (id: string, text: string) => ({
  id: BotMemoryNoteId.make(id),
  text,
  createdAt: "2026-12-24T10:00:00.000Z",
  updatedAt: "2026-12-24T10:00:00.000Z",
});

describe("buildBotMemory", () => {
  it("keeps the newest notes and skips one that does not fit", () => {
    const old = Array.from({ length: 8 }, (_, index) => note(`old${index}`, "x".repeat(480)));
    const memory = buildBotMemory([
      ...old,
      note("short", "Likes tea."),
      note("new", "y".repeat(480)),
    ]);
    expect(memory).toContain("[new]");
    expect(memory).toContain("[short]");
    expect(memory).toContain("[old7]");
    expect(memory).not.toContain("[old0]");
    expect(memory.indexOf("[old7]")).toBeLessThan(memory.indexOf("[new]"));
    expect(memory).toMatch(/- \d more: call `bot_memory_read`\./);

    const long = buildBotMemory([note("a", "Lives in Pune."), note("b", "z".repeat(4_000))]);
    expect(long).toContain("Lives in Pune.");
    expect(long).toContain("- 1 more");
  });
});

describe("botMemoryChanges", () => {
  it("names only the notes that came or went", () => {
    const before = buildBotMemory([note("a", "Likes tea."), note("b", "Works late.")]);
    const after = buildBotMemory([note("a", "Likes tea."), note("c", "Works early.")]);
    expect(botMemoryChanges(before, after)).toBe(
      [
        "<bot_memory_changes>",
        "Your memory changed since this session loaded it.",
        "Now also:",
        "- [c] Works early.",
        "No longer:",
        "- [b] Works late.",
        "</bot_memory_changes>",
      ].join("\n"),
    );
    expect(botMemoryChanges(before, before)).toBeUndefined();
  });
});
