import { RunId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import { bubbleTier, callPhase, plainReply, unseenBrief } from "./desktopPetsLogic";

describe("bubbleTier", () => {
  it("keeps a short answer whole in a small bubble, longer reading time for longer text", () => {
    const short = bubbleTier("Done. The build is green.");
    expect(short).toMatchObject({ width: 260, more: false, text: "Done. The build is green." });
    expect(bubbleTier("x".repeat(200))).toMatchObject({ width: 300, more: false });
    expect(bubbleTier("x".repeat(200)).ms).toBeGreaterThan(short.ms);
  });

  it("shows a long answer's opening by whole sentences, with the rest behind More", () => {
    const opening = `${"One sentence here. ".repeat(20)}`;
    const tier = bubbleTier(`${opening}\n\nThe detail nobody hears.`);
    expect(tier.more).toBe(true);
    expect(tier.text.length).toBeLessThanOrEqual(280);
    expect(tier.text.endsWith(".")).toBe(true);
    expect(tier.text).not.toContain("detail");
  });
});

describe("plainReply", () => {
  it("drops Markdown marks and code from a reply", () => {
    expect(plainReply("**Done.** See [the PR](https://x.y).\n```\ncode\n```")).toBe(
      "Done. See the PR.",
    );
  });
});

describe("callPhase", () => {
  const since = "2026-12-10T10:00:00.000Z";
  const start = Date.parse(since);
  it("calls until the other bot starts, slows after 45 seconds and is forgotten after 10 minutes", () => {
    expect(callPhase({ phase: "calling", since }, start + 50_000)).toBe("calling");
    expect(callPhase({ phase: "answering", since }, start + 1_000)).toBe("answering");
    expect(callPhase({ phase: "answering", since }, start + 46_000)).toBe("slow");
    expect(callPhase({ phase: "answering", since }, start + 11 * 60_000)).toBeNull();
    expect(callPhase({ phase: "failed", since }, start + 1_000)).toBe("failed");
  });
});

describe("unseenBrief", () => {
  const at = "2026-01-15T13:00:00.000Z";
  const nowMs = Date.parse(at) + 60_000;
  const brief = {
    runId: RunId.make("run-2"),
    trigger: "brief" as const,
    outcome: "replied" as const,
    at,
  };

  it("holds the brief while it is the latest run the user has not seen", () => {
    const runs = [{ ...brief, outcome: "running" as const }];
    expect(unseenBrief(runs, "run-2", null, nowMs)).toEqual({ runId: "run-2", ready: false });
    expect(unseenBrief([brief], "run-2", null, nowMs)).toEqual({ runId: "run-2", ready: true });
  });

  it("lets it go once seen, answered, quiet, or a day old", () => {
    expect(unseenBrief([brief], "run-2", "run-2", nowMs)).toBeNull();
    expect(unseenBrief([brief], "run-3", null, nowMs)).toBeNull();
    expect(unseenBrief([{ ...brief, outcome: "stayed_quiet" }], "run-2", null, nowMs)).toBeNull();
    expect(unseenBrief([brief], "run-2", null, nowMs + 13 * 60 * 60_000)).toBeNull();
  });
});
