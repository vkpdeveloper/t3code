import { describe, expect, it } from "vite-plus/test";

import { createDriftSegmenter, type DriftSegment, isEmptyUtterance } from "./driftSegmenter";
import jfk from "./fixtures/jfk-frame-rms.json" with { type: "json" };

const FRAME = 320;

/** A 20 ms frame with the given RMS level, as a tone. */
function tone(rms: number): Float32Array {
  const frame = new Float32Array(FRAME);
  for (let i = 0; i < FRAME; i++)
    frame[i] = rms * Math.SQRT2 * Math.sin((2 * Math.PI * 220 * i) / 16_000);
  return frame;
}

function run(levels: ReadonlyArray<number>) {
  const segmenter = createDriftSegmenter();
  const events: Array<{ readonly at: number; readonly segment: DriftSegment }> = [];
  levels.forEach((rms, index) => {
    for (const segment of segmenter.push(tone(rms))) events.push({ at: (index + 1) * 20, segment });
  });
  return events;
}

describe("createDriftSegmenter", () => {
  // Kennedy pauses for well over half a second between phrases, in a noisy hall.
  it("splits a real recording into its spoken phrases", () => {
    const events = run(jfk.rms);
    const starts = events
      .filter((event) => event.segment.kind === "start")
      .map((event) => event.at);
    const ends = events.filter((event) => event.segment.kind === "end").map((event) => event.at);
    expect(starts).toEqual([200, 3_380, 5_520, 8_300]);
    expect(ends).toEqual([3_260, 4_780, 8_020, 10_680]);
    const pieces = events.flatMap((event) =>
      event.segment.kind === "piece" ? [event.segment.pcm.length / 16] : [],
    );
    // "ask not" is two pieces: a short breath inside it cuts one early, for transcription.
    expect(pieces).toEqual([3_260, 560, 520, 2_460, 2_320]);
  });

  it("lets a steady hum after speech end the utterance, and never opens one itself", () => {
    const speech = Array.from({ length: 50 }, (_, index) => (index % 4 === 0 ? 0.05 : 0.2));
    const hum = Array.from({ length: 200 }, () => 0.03);
    const events = run([...Array.from({ length: 25 }, () => 0.001), ...speech, ...hum]);
    expect(events.map((event) => event.segment.kind)).toEqual(["start", "piece", "end"]);
    expect(events.at(-1)!.at).toBeLessThan((25 + 50 + 60) * 20);
  });
});

describe("isEmptyUtterance", () => {
  it("drops empty, filler and noise transcripts and keeps real requests", () => {
    expect(isEmptyUtterance("", 400)).toBe(true);
    expect(isEmptyUtterance("Um... uh.", 800)).toBe(true);
    expect(isEmptyUtterance("Thank you.", 600)).toBe(true);
    expect(isEmptyUtterance("Thank you.", 2_000)).toBe(false);
    expect(isEmptyUtterance("Stop.", 400)).toBe(false);
    expect(isEmptyUtterance("open Chrome", 900)).toBe(false);
  });
});
