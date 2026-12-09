import { RunId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import { botRunOutcomes, isUnattendedBotRun, newBotReplies } from "./botNotifications.logic";

const run = RunId.make("run-1");
const at = "2026-12-09T10:00:00.000Z";
const outcomes = (outcome: "running" | "replied" | "stayed_quiet" | "failed") =>
  botRunOutcomes({ recentRuns: [{ runId: run, outcome, at }] });

describe("bot notifications", () => {
  it.each([
    { from: "running", to: "replied", notifies: true },
    { from: "running", to: "stayed_quiet", notifies: false },
    { from: "running", to: "failed", notifies: false },
    { from: "replied", to: "replied", notifies: false },
  ] as const)("a run going from $from to $to notifies: $notifies", (row) => {
    expect(newBotReplies(outcomes(row.from), outcomes(row.to))).toEqual(row.notifies ? [run] : []);
  });

  it("does not replay replies for a bot seen for the first time", () => {
    expect(newBotReplies(undefined, outcomes("replied"))).toEqual([]);
  });

  it("tells a run the bot started on its own from the user's", () => {
    const bot = { recentRuns: [{ runId: run, outcome: "running" as const, at }] };
    expect(isUnattendedBotRun(bot, run)).toBe(true);
    expect(isUnattendedBotRun(bot, RunId.make("run-typed"))).toBe(false);
  });
});
