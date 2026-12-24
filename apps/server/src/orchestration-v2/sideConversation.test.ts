import { MessageId, ProviderThreadId, RunId } from "@t3tools/contracts/baseSchemas";
import type {
  OrchestrationV2Run,
  OrchestrationV2TurnItem,
} from "@t3tools/contracts/orchestrationV2";
import { describe, expect, it } from "vite-plus/test";

import { renderSideContext, SIDE_CONTEXT_MAX_BYTES, sideContextPlan } from "./sideConversation.ts";

const MAIN = ProviderThreadId.make("provider-thread:main");
const SIDE = ProviderThreadId.make("provider-thread:side");

const run = (
  ordinal: number,
  providerThreadId: ProviderThreadId,
  extra: Partial<OrchestrationV2Run> = {},
) => ({
  id: RunId.make(`run:${ordinal}`),
  ordinal,
  status: "completed" as const,
  startedAt: null,
  providerThreadId,
  userMessageId: MessageId.make(`message:${ordinal}`),
  ...extra,
});

const item = (runOrdinal: number, type: "user_message" | "assistant_message", text: string) =>
  ({
    runId: RunId.make(`run:${runOrdinal}`),
    type,
    text,
    createdBy: "user",
  }) as OrchestrationV2TurnItem;

describe("sideContextPlan", () => {
  it("tells the conversation the side runs since its last prompt, not before a /compact", () => {
    const runs = [
      run(1, MAIN),
      run(2, SIDE, { freshContext: true, sideConversation: true }),
      run(3, MAIN),
      run(4, SIDE),
      run(5, MAIN),
    ];
    const plan = sideContextPlan({
      run: run(6, MAIN, { status: "running" }),
      runs,
      providerThreads: [
        { id: MAIN, firstRunOrdinal: 1 },
        { id: SIDE, firstRunOrdinal: 2 },
      ],
      // Run 3 was a /compact: it took no prompt, so run 2 is still news.
      slashCommandMessageIds: new Set(["message:3", "message:5"]),
      contextBoundary: 0,
    });
    expect(plan).toEqual({
      kind: "missed",
      runIds: [RunId.make("run:2"), RunId.make("run:4")],
      omitted: 0,
    });
  });

  it("starts a side run from the runs after the thread's last /clear", () => {
    const side = run(5, SIDE, { status: "running", freshContext: true, sideConversation: true });
    const plan = sideContextPlan({
      run: side,
      runs: [run(1, MAIN), run(2, MAIN, { freshContext: true }), run(3, MAIN), run(4, MAIN)],
      providerThreads: [],
      slashCommandMessageIds: new Set(),
      contextBoundary: 2,
    });
    expect(plan?.runIds).toEqual([RunId.make("run:2"), RunId.make("run:3"), RunId.make("run:4")]);
  });
});

describe("renderSideContext", () => {
  it("keeps the newest exchanges under the byte cap and leaves out runs with no reply", () => {
    const items = [
      item(1, "user_message", "oldest"),
      ...[1, 2, 3, 4, 5, 6, 7].map((ordinal) =>
        item(ordinal, "assistant_message", "x".repeat(5_000)),
      ),
      item(8, "user_message", "quiet"),
      item(9, "user_message", "newest"),
      item(9, "assistant_message", "done"),
    ];
    const text = renderSideContext(
      {
        kind: "missed",
        runIds: [1, 2, 3, 4, 5, 6, 7, 8, 9].map((ordinal) => RunId.make(`run:${ordinal}`)),
        omitted: 0,
      },
      items,
    );
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(SIDE_CONTEXT_MAX_BYTES);
    expect(text).toContain("[User] newest\n[You] done");
    expect(text).toContain("[cut]");
    expect(text).toMatch(/\(\d+ earlier runs not shown\.\)/u);
    expect(text).not.toContain("[User] oldest");
    expect(text).not.toContain("[User] quiet");
  });
});
