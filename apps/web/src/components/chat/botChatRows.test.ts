import { EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts";
import { formatThreadLink } from "@t3tools/shared/threadLinks";
import { describe, expect, it } from "vite-plus/test";

import type { TimelineEntry } from "../../session-logic";
import { deriveBotChatRows } from "./botChatRows";

const environmentId = EnvironmentId.make("env-1");

function message(
  id: string,
  role: "user" | "assistant",
  createdAt: string,
  text = id,
): TimelineEntry {
  return {
    id,
    kind: "message",
    createdAt,
    message: {
      id: MessageId.make(id),
      role,
      text,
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
  it("puts a session under the latest reply linking it, else the first after it started, or last", () => {
    const rows = deriveBotChatRows({
      environmentId,
      timelineEntries: [
        message("ask", "user", "2026-12-12T10:00:00.000Z"),
        message("started", "assistant", "2026-12-12T10:00:20.000Z"),
        message("ask-again", "user", "2026-12-12T10:05:00.000Z"),
        message(
          "update",
          "assistant",
          "2026-12-12T10:05:02.000Z",
          `Still on ${formatThreadLink({ environmentId: null, threadId: ThreadId.make("fix-login") }, "Fix login")}`,
        ),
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
    ).toEqual(["ask", "started", "early", "ask-again", "update", "fix-login", "new-one"]);
  });
});
