import { EnvironmentId, RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRecentRun } from "@t3tools/contracts/bot";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import type { OrchestrationMessageContext } from "@t3tools/contracts/composerContext";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import { botChatExtras, botRetryMessage, placeBotChatExtras } from "./botChat.ts";

const at = (time: string) => `2026-12-09T${time}:00.000Z`;
const failedRun = (id: string, time: string): BotRecentRun => ({
  runId: RunId.make(id),
  trigger: "routine",
  outcome: "failed",
  at: at(time),
  failure: { reason: "usage_limit", message: "", about: "Morning summary", retryable: true },
});
const message = (id: string, role: "user" | "assistant", time: string) => ({
  id,
  role,
  createdAt: at(time),
  runId: RunId.make(`run-${id}`),
});
const base = {
  recentRuns: [],
  sessions: [],
  turnItems: [],
  messages: [],
  since: null,
  opened: null,
  canRetryRuns: true,
};

describe("botChatExtras", () => {
  it("marks what came in since the last visit, and nothing that comes in while open", () => {
    const opened = { lastVisitedAt: at("08:00"), at: at("12:00") };
    const messages = [message("a", "assistant", "07:00"), message("b", "assistant", "09:00")];
    const rows = (shown: typeof messages, recentRuns: ReadonlyArray<BotRecentRun> = []) =>
      placeBotChatExtras(
        shown,
        botChatExtras({ ...base, messages: shown, opened, recentRuns }),
        (extra) => ({ id: extra.kind }),
      ).map((row) => row.id);

    expect(rows(messages)).toEqual(["a", "new", "b"]);
    expect(rows(messages, [failedRun("f", "08:30")])).toEqual(["a", "new", "run-failed", "b"]);
    expect(rows([message("live", "assistant", "12:30")])).toEqual(["live"]);
    // They wrote from another device since, so they saw the rest there.
    expect(rows([message("own", "user", "08:30"), message("reply", "assistant", "08:31")])).toEqual(
      ["own", "reply"],
    );
  });

  it("shows a routine that keeps failing once, a stop by the user and an ended session", () => {
    const stop = (id: string, stoppedBy?: unknown) => ({
      item: {
        type: "run_interrupt_request" as const,
        runId: RunId.make(id),
        updatedAt: DateTime.makeUnsafe(at("11:00")),
        ...(stoppedBy === undefined ? {} : { stoppedBy }),
      },
    });
    const extras = botChatExtras({
      ...base,
      since: at("05:00"),
      recentRuns: [
        failedRun("third", "10:00"),
        failedRun("second", "09:00"),
        failedRun("first", "07:00"),
        failedRun("before-the-chat", "04:00"),
      ],
      messages: [message("a", "assistant", "08:00")],
      turnItems: [stop("mine"), stop("by-an-agent", { threadId: "other" })],
      sessions: [
        {
          ref: { environmentId: EnvironmentId.make("laptop"), threadId: ThreadId.make("s") },
          title: "Fix the login test",
          status: "done",
          runStartedAt: at("11:48"),
          runEndedAt: at("12:00"),
        },
      ],
    });
    expect(
      extras.map((extra) => ("runId" in extra ? `${extra.kind}:${extra.runId}` : extra.kind)),
    ).toEqual(["run-failed:first", "run-failed:third", "stopped-by-you:mine", "session-ended"]);
    expect(extras.at(-1)).toMatchObject({ outcome: "done", tookMs: 12 * 60_000 });
  });
});

describe("botRetryMessage", () => {
  it("sends the user's message again with its attachments and quote, and nobody else's", () => {
    const attachments = [{ type: "file", id: "att-1", name: "log.txt" }] as never as [
      ChatAttachment,
    ];
    const context = {
      version: 1,
      records: [{ kind: "response" }],
    } as never as OrchestrationMessageContext;
    const own = { role: "user", text: "@[quote](x) look at this", attachments, context };
    expect(botRetryMessage(own)).toEqual({ text: own.text, attachments, context });
    expect(botRetryMessage({ ...own, createdBy: "agent" })).toBeNull();
  });
});
