import { RunId } from "@t3tools/contracts/baseSchemas";
import { describe, expect, it } from "vite-plus/test";

import { botChatActivity } from "./botChatActivity.ts";

describe("botChatActivity", () => {
  const run = RunId.make("run-live");
  const step = (item: Record<string, unknown>) => ({
    item: { runId: run, status: "running", title: null, ...item } as never,
  });
  it.each([
    { item: { type: "command_execution", input: "rg -n deploy src | head" }, kind: "exploring" },
    { item: { type: "command_execution", input: "vp test run" }, kind: "running" },
    { item: { type: "file_change" }, kind: "building" },
    { item: { type: "dynamic_tool", toolName: "mcp__t3-code__preview_open" }, kind: "browsing" },
    { item: { type: "reasoning", text: "Hmm" }, kind: "thinking" },
  ])("names $item.type as $kind", ({ item, kind }) => {
    expect(botChatActivity([step(item)], run)?.kind).toBe(kind);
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
    expect(botChatActivity([reply], null)).toBeNull();
  });
});
