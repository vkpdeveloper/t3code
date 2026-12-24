import { BotId, EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { BotPetId } from "@t3tools/contracts/botPets";
import type { BotContextRecord } from "@t3tools/contracts/composerContext";
import { describe, expect, it } from "vite-plus/test";

import {
  botMentionCandidates,
  botTagPlan,
  botTagRequest,
  matchBotMentions,
} from "./botMentions.ts";

const desktop = EnvironmentId.make("env-desktop");
const vps = EnvironmentId.make("env-vps");
const threadId = ThreadId.make("thread-1");

const bot = (id: string, name: string, extra: { paused?: boolean; threadId?: string } = {}) => ({
  id: BotId.make(id),
  name,
  pet: BotPetId.make("cat"),
  threadId: ThreadId.make(extra.threadId ?? `thread-${id}`),
  paused: extra.paused ?? false,
});

describe("botMentionCandidates", () => {
  it("labels other machines, prefers the thread machine's link, and leaves out paused bots and the thread's own bot", () => {
    const candidates = botMentionCandidates({
      threadEnvironmentId: desktop,
      threadId,
      connected: [
        {
          environmentId: desktop,
          machine: "Desktop",
          bots: [bot("pixel", "Pixel"), bot("own", "Own", { threadId: "thread-1" })],
        },
        {
          environmentId: vps,
          machine: "vps",
          bots: [bot("goldie", "Goldie"), bot("nap", "Nap", { paused: true })],
        },
      ],
      linked: [{ environmentId: vps, machine: "vps", bots: [{ ...bot("goldie", "Goldie") }] }],
    });
    expect(candidates.map((c) => [c.name, c.machine, c.viaLink])).toEqual([
      ["Pixel", undefined, false],
      ["Goldie", "vps", true],
    ]);
    expect(matchBotMentions(candidates, "gol").map((c) => c.name)).toEqual(["Goldie"]);
    expect(matchBotMentions(candidates, "")).toHaveLength(2);
  });
});

const record = (
  fields: Partial<BotContextRecord> & Pick<BotContextRecord, "contextId" | "label">,
) =>
  ({
    version: 1,
    kind: "bot",
    environmentId: desktop,
    botId: BotId.make("pixel"),
    pet: "cat",
    ...fields,
  }) as BotContextRecord;

describe("botTagPlan", () => {
  const pixel = record({ contextId: "bot-pixel" as BotContextRecord["contextId"], label: "Pixel" });
  const chip = "[Pixel](t3-context://v1/bot/bot-pixel)";

  it("sends a message that starts with a bot to the bot only", () => {
    const plan = botTagPlan(`  ${chip} why does this test keep failing?`, [pixel]);
    expect(plan).toEqual({
      botsOnly: true,
      text: "@Pixel why does this test keep failing?",
      bots: [pixel],
    });
  });

  it("sends a bot named later in the text to both", () => {
    const plan = botTagPlan(`Fix the build, and ${chip} keep an eye on it`, [pixel]);
    expect(plan?.botsOnly).toBe(false);
    expect(plan?.text).toBe("Fix the build, and @Pixel keep an eye on it");
  });

  it("is null without a bot chip", () => {
    expect(botTagPlan("@Pixel plain text", [pixel])).toBeNull();
    expect(botTagPlan(`${chip} hi`, [])).toBeNull();
  });
});

describe("botTagRequest", () => {
  const base = { threadEnvironmentId: desktop, threadId, text: "@Pixel hi" };
  const contextId = "bot-x" as BotContextRecord["contextId"];

  it("sends a tag for a bot on the thread's machine there", () => {
    expect(botTagRequest({ ...base, bot: record({ contextId, label: "Pixel" }) })).toEqual({
      environmentId: desktop,
      input: { threadId, bot: { name: "Pixel", id: "pixel" }, text: "@Pixel hi" },
    });
  });

  it("sends a tag for a bot the thread's machine links to through that machine", () => {
    const goldie = record({ contextId, label: "Goldie", environmentId: vps, viaLink: true });
    expect(botTagRequest({ ...base, bot: goldie }).environmentId).toBe(desktop);
    expect(botTagRequest({ ...base, bot: goldie }).input.bot.environmentId).toBe(vps);
  });

  it("sends a tag for a bot elsewhere to the bot's machine, naming the thread's", () => {
    const goldie = record({ contextId, label: "Goldie", environmentId: vps });
    const request = botTagRequest({ ...base, bot: goldie });
    expect(request.environmentId).toBe(vps);
    expect(request.input.threadEnvironmentId).toBe(desktop);
  });
});
