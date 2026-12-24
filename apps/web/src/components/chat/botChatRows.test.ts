import { EnvironmentId, MessageId, RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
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
  runId: RunId | null = null,
): TimelineEntry {
  return {
    id,
    kind: "message",
    createdAt,
    message: {
      id: MessageId.make(id),
      role,
      text,
      runId,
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

describe("deriveBotChatRows status line", () => {
  const lineOf = (
    timelineEntries: TimelineEntry[],
    isWorking: boolean,
    activity: Parameters<typeof deriveBotChatRows>[0]["activity"],
  ) =>
    deriveBotChatRows({ environmentId, timelineEntries, isWorking, activity }).flatMap((row) =>
      row.kind === "bot-status" ? [row.activity?.kind ?? "kept place"] : [],
    );
  const ask = message("ask", "user", "2026-12-12T10:00:00.000Z");
  const reply = message("reply", "assistant", "2026-12-12T10:00:05.000Z");

  it("never shows beside the reply, and keeps its place when a run ends without one", () => {
    expect(lineOf([ask], true, { kind: "thinking" })).toEqual(["thinking"]);
    // A reply that arrives whole takes the line's place while the run still says it thinks.
    expect(lineOf([ask, reply], true, { kind: "thinking" })).toEqual([]);
    expect(lineOf([ask, reply], false, null)).toEqual([]);
    // A step after the reply brings the line back below it.
    expect(lineOf([ask, reply], true, { kind: "running" })).toEqual(["running"]);
    // Without a reply the list keeps the line's height, so it doesn't drop.
    expect(lineOf([ask], false, null)).toEqual(["kept place"]);
  });

  it("says a run the user's message started failed, until they send another", () => {
    const runId = RunId.make("run-1");
    const asked = message("ask", "user", "2026-12-12T10:00:00.000Z", "ask", runId);
    const failedFor = (timelineEntries: TimelineEntry[], failedRunId = runId) =>
      deriveBotChatRows({
        environmentId,
        timelineEntries,
        isWorking: false,
        activity: null,
        latestRun: {
          runId: failedRunId,
          status: "failed",
          startedAt: "2026-12-12T10:00:01.000Z",
          completedAt: "2026-12-12T10:00:09.000Z",
          turnEnded: true,
        },
      }).flatMap((row) => (row.kind === "bot-status" && row.failed ? [row.failed.message.id] : []));
    expect(failedFor([asked])).toEqual([MessageId.make("ask")]);
    // A run the user's message didn't start, such as a routine's, is not theirs to retry.
    expect(failedFor([asked], RunId.make("routine"))).toEqual([]);
    // Sending again clears it before the new run starts.
    expect(failedFor([asked, message("again", "user", "2026-12-12T10:01:00.000Z")])).toEqual([]);
  });
});
