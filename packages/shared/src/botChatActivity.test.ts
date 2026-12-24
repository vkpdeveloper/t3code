import { RunId } from "@t3tools/contracts/baseSchemas";
import { describe, expect, it } from "vite-plus/test";

import { botChatActivity, botStep } from "./botChatActivity.ts";

describe("botChatActivity", () => {
  const run = RunId.make("run-live");
  const step = (item: Record<string, unknown>) => ({
    item: { runId: run, status: "running", title: null, ...item } as never,
  });
  it.each([
    {
      item: { type: "command_execution", input: "rg -n deploy src | head" },
      kind: "reading",
      sent: "exploring",
    },
    { item: { type: "command_execution", input: "vp test run" }, kind: "running", sent: "running" },
    { item: { type: "file_change" }, kind: "editing", sent: "building" },
    { item: { type: "web_search" }, kind: "searching", sent: "browsing" },
    {
      item: { type: "dynamic_tool", toolName: "mcp__t3-code__preview_open" },
      kind: "browsing",
      sent: "browsing",
    },
    { item: { type: "reasoning", text: "Hmm" }, kind: "thinking", sent: "thinking" },
  ])("names $item.type as $kind, sent as $sent", ({ item, kind, sent }) => {
    expect(botStep([step(item)], run)?.kind).toBe(kind);
    expect(botChatActivity([step(item)], run)?.kind).toBe(sent);
  });

  it("waits on a running subagent once its own step is done, and yields to a streaming reply", () => {
    const subagent = step({ type: "subagent", title: "Release notes" });
    const done = step({ type: "command_execution", input: "ls", status: "completed" });
    expect(botChatActivity([subagent, done], run)).toEqual({
      kind: "waiting",
      name: "Release notes",
      threadId: null,
    });
    const reply = step({ type: "assistant_message", streaming: true, text: "Checking" });
    expect(botChatActivity([subagent, done, reply], run)).toBeNull();
    expect(botStep([subagent, done, reply], run)?.kind).toBe("writing");
    expect(botChatActivity([reply], null)).toBeNull();
  });
});
