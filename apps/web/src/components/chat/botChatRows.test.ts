import { EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import type { TimelineEntry } from "../../session-logic";
import { deriveBotChatRows } from "./botChatRows";

const environmentId = EnvironmentId.make("env-1");

function message(id: string, role: "user" | "assistant", createdAt: string): TimelineEntry {
  return {
    id,
    kind: "message",
    createdAt,
    message: {
      id: MessageId.make(id),
      role,
      text: id,
      runId: null,
      streaming: false,
      createdAt,
      updatedAt: createdAt,
    },
  };
}

const session = (threadId: string, startedAt: string) => ({
  ref: { environmentId, threadId: ThreadId.make(threadId) },
  startedAt,
});

describe("deriveBotChatRows sessions", () => {
  it("puts a session under the bot's first reply after it started, or last until that reply comes", () => {
    const rows = deriveBotChatRows({
      timelineEntries: [
        message("ask", "user", "2026-12-12T10:00:00.000Z"),
        message("started", "assistant", "2026-12-12T10:00:20.000Z"),
        message("ask-again", "user", "2026-12-12T10:05:00.000Z"),
      ],
      isWorking: true,
      activity: null,
      sessions: [
        // Started before the user wrote: under the bot's first reply.
        session("early", "2026-12-12T09:59:00.000Z"),
        session("fix-login", "2026-12-12T10:00:10.000Z"),
        session("new-one", "2026-12-12T10:05:05.000Z"),
      ],
    });
    expect(
      rows
        .filter((row) => row.kind !== "bot-time")
        .map((row) =>
          row.kind === "bot-sessions" ? row.refs.map((ref) => ref.threadId).join(",") : row.id,
        ),
    ).toEqual(["ask", "started", "early,fix-login", "ask-again", "new-one"]);
  });
});
