import { describe, expect, it } from "vite-plus/test";

import {
  engagementLine,
  type SourceUpdate,
  summarizeEngagement,
  UPDATE_REPLY_WINDOW_MS,
  updateSource,
} from "./botEngagement.ts";

const HOUR = 60 * 60 * 1_000;
const now = 100 * HOUR;
// Newest first, a day apart, ending a day ago.
const updates = (...takes: ReadonlyArray<Partial<SourceUpdate>>): ReadonlyArray<SourceUpdate> =>
  takes.map((take, index) => ({
    finishedAtMs: now - (index + 1) * 24 * HOUR,
    reaction: null,
    replied: false,
    ...take,
  }));

describe("summarizeEngagement", () => {
  it("says nothing with fewer than three settled updates", () => {
    expect(summarizeEngagement(updates({}, {}), null, now)).toBeNull();
    const recent = {
      finishedAtMs: now - UPDATE_REPLY_WINDOW_MS / 2,
      reaction: null,
      replied: false,
    };
    // The newest is still inside its reply window, so only two count.
    expect(summarizeEngagement([recent, ...updates({}, {})], null, now)).toBeNull();
  });

  it("counts a run of unanswered updates, and whether the user opened them", () => {
    expect(summarizeEngagement(updates({}, {}, {}, {}), null, now)).toEqual({
      kind: "ignored",
      count: 4,
      opened: false,
    });
    expect(summarizeEngagement(updates({}, {}, {}, { replied: true }), now, now)).toEqual({
      kind: "ignored",
      count: 3,
      opened: true,
    });
  });

  it("lets a dislike outweigh as many likes", () => {
    expect(
      summarizeEngagement(updates({ reaction: "👎🏽" }, { replied: true }, {}), null, now),
    ).toEqual({ kind: "disliked" });
    expect(
      summarizeEngagement(
        updates({ reaction: "👎" }, { replied: true }, { reaction: "🎉" }),
        null,
        now,
      ),
    ).toEqual({ kind: "engaged" });
  });

  it("keeps updates coming when the user mostly answers them", () => {
    expect(
      summarizeEngagement(updates({ replied: true }, {}, { reaction: "👍" }, {}), null, now),
    ).toEqual({ kind: "engaged" });
    expect(summarizeEngagement(updates({ replied: true }, {}, {}, {}), null, now)).toBeNull();
  });
});

describe("engagementLine", () => {
  it("names the source the bot was woken by", () => {
    expect(
      engagementLine(updateSource("routine", "task-1"), {
        kind: "ignored",
        count: 4,
        opened: true,
      }),
    ).toBe("Your last 4 updates on this routine got no reply; speak only if something changed.");
    expect(engagementLine(updateSource("session", "all"), { kind: "engaged" })).toBe(
      "The user usually answers your updates on session news; keep them coming.",
    );
  });
});
