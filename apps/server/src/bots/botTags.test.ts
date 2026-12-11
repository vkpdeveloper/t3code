import { describe, expect, it } from "vite-plus/test";

import { linkedWatchWakeText, tagPrompt, threadExcerpt } from "./botTags.ts";

describe("tagPrompt", () => {
  it("points a bot that can reach the thread at it, and one that cannot at its excerpt", () => {
    const there = tagPrompt({
      thread: { threadId: "t-1", title: "Fix login", machine: "vps", environmentId: "env-vps" },
      text: "@Pixel watch it",
    });
    expect(there).toContain('"Fix login" on vps (thread t-1, environmentId env-vps)');
    expect(there).toContain("`t3_thread_read` (with that environmentId)");
    expect(there).toContain("`bot_reply_in_thread`");

    const unreachable = tagPrompt({
      thread: { threadId: "t-1", title: "Fix login", machine: "laptop", excerpt: "Agent: done" },
      text: "thoughts?",
    });
    expect(unreachable).not.toContain("t3_thread_read");
    expect(unreachable).toContain(
      "You cannot reach that machine; its latest messages:\n\nAgent: done",
    );
  });
});

describe("threadExcerpt", () => {
  it("keeps the latest exchanges and clips long ones", () => {
    const messages = Array.from({ length: 8 }, (_, index) => ({
      role: index % 2 === 0 ? ("user" as const) : ("assistant" as const),
      text: index === 7 ? "x".repeat(2_000) : `message ${index}`,
      streaming: false,
    }));
    const excerpt = threadExcerpt(messages);
    expect(excerpt.startsWith("User: message 2")).toBe(true);
    expect(excerpt).not.toContain("message 1\n");
    expect(excerpt.endsWith("…")).toBe(true);
    expect(threadExcerpt([])).toBe("(No messages yet.)");
  });
});

describe("linkedWatchWakeText", () => {
  const session = { threadId: "t-1", title: "Fix login" };

  it("says a run's end ends the watch, with the goal to check", () => {
    const text = linkedWatchWakeText({
      session,
      wakes: [{ kind: "finished", key: "run:1", detail: "completed" }],
      goal: "tests pass",
    });
    expect(text).toContain("cannot read or act in it");
    expect(text).toContain("This ends your watch of it.");
    expect(text).toContain("Their goal:\ntests pass");
  });

  it("lets a note that needs no look stay quiet", () => {
    const text = linkedWatchWakeText({
      session,
      wakes: [{ kind: "set-aside", key: "aside:1", detail: "archived" }],
      goal: null,
    });
    expect(text).toContain("`bot_stay_quiet`");
    expect(text).not.toContain("ends your watch");
  });
});
