import { describe, expect, it } from "@effect/vitest";
import * as DateTime from "effect/DateTime";

import { dueMorningBriefAt, morningBriefSinceMs, nextMorningBriefAt } from "./morningBrief.ts";

const at = (iso: string) => Date.parse(iso);
const iso = (ms: number | null) =>
  ms === null ? null : DateTime.formatIso(DateTime.makeUnsafe(ms));
const newYork = { time: "08:00", timeZone: "America/New_York" };

describe("morning brief schedule", () => {
  it("runs at the time in the user's zone, not the server's", () => {
    expect(iso(nextMorningBriefAt(newYork, at("2026-01-15T10:00:00Z")))).toBe(
      "2026-01-15T13:00:00.000Z",
    );
    expect(
      iso(
        nextMorningBriefAt({ time: "08:00", timeZone: "Asia/Kolkata" }, at("2026-01-15T10:00:00Z")),
      ),
    ).toBe("2026-01-16T02:30:00.000Z");
  });

  it("keeps the wall time across a daylight-saving change", () => {
    expect(iso(nextMorningBriefAt(newYork, at("2026-03-07T14:00:00Z")))).toBe(
      "2026-03-08T12:00:00.000Z",
    );
  });

  it("has no time for an unknown zone", () => {
    expect(nextMorningBriefAt({ time: "08:00", timeZone: "Mars/Olympus" }, 0)).toBeNull();
  });

  it("is due once its time passes, and only once", () => {
    const lastAt = at("2026-01-14T20:00:00Z");
    expect(dueMorningBriefAt(newYork, lastAt, at("2026-01-15T12:59:00Z"))).toBeNull();
    const due = dueMorningBriefAt(newYork, lastAt, at("2026-01-15T13:00:05Z"));
    expect(iso(due)).toBe("2026-01-15T13:00:00.000Z");
    expect(dueMorningBriefAt(newYork, due!, at("2026-01-15T13:00:10Z"))).toBeNull();
  });

  it("waits for tomorrow when turned on after today's time", () => {
    const turnedOn = at("2026-01-15T15:00:00Z");
    expect(dueMorningBriefAt(newYork, turnedOn, at("2026-01-15T15:00:05Z"))).toBeNull();
    expect(iso(dueMorningBriefAt(newYork, turnedOn, at("2026-01-16T13:01:00Z")))).toBe(
      "2026-01-16T13:00:00.000Z",
    );
  });

  it("is still sent by a server back within a few hours, not later", () => {
    const lastAt = at("2026-01-14T13:00:00Z");
    expect(iso(dueMorningBriefAt(newYork, lastAt, at("2026-01-15T16:30:00Z")))).toBe(
      "2026-01-15T13:00:00.000Z",
    );
    expect(dueMorningBriefAt(newYork, lastAt, at("2026-01-15T17:30:00Z"))).toBeNull();
  });

  it("covers the night, or everything since the last brief when one was held back", () => {
    const slot = at("2026-01-15T13:00:00Z");
    expect(iso(morningBriefSinceMs(slot, at("2026-01-14T13:00:00Z")))).toBe(
      "2026-01-15T01:00:00.000Z",
    );
    expect(iso(morningBriefSinceMs(slot, at("2026-01-12T13:00:00Z")))).toBe(
      "2026-01-12T13:00:00.000Z",
    );
  });
});
