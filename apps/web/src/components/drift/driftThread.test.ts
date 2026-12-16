import { EnvironmentId, ThreadId } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import { driftDay, reusableDriftThread } from "./driftThread";

const environmentId = EnvironmentId.make("env-local");
const threadId = ThreadId.make("thread-drift");
const noon = new Date(2026, 11, 16, 12, 0);
const pointer = { environmentId, threadId, day: driftDay(noon) };
const live = { archivedAt: null, deletedAt: null };

describe("reusableDriftThread", () => {
  it("keeps the day's thread until local midnight", () => {
    expect(reusableDriftThread(pointer, environmentId, live, new Date(2026, 11, 16, 23, 59))).toBe(
      threadId,
    );
    expect(reusableDriftThread(pointer, environmentId, live, new Date(2026, 11, 17, 0, 1))).toBe(
      null,
    );
  });

  it("starts a new thread when the old one is gone or on another environment", () => {
    expect(reusableDriftThread(pointer, environmentId, null, noon)).toBe(null);
    expect(
      reusableDriftThread(pointer, environmentId, { ...live, archivedAt: "2026-12-16" }, noon),
    ).toBe(null);
    expect(
      reusableDriftThread(pointer, environmentId, { ...live, deletedAt: "2026-12-16" }, noon),
    ).toBe(null);
    expect(reusableDriftThread(pointer, EnvironmentId.make("env-remote"), live, noon)).toBe(null);
  });
});
