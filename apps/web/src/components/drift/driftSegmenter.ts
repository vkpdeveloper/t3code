/**
 * Cuts Drift's always-on microphone into what the user says. An energy gate with an adaptive
 * noise floor finds speech; a short pause cuts a piece, which is transcribed at once, and a longer
 * one ends the utterance. The numbers follow freefall's measurements: below 500 ms a pause cut
 * off words said after a short breath.
 */
export const DRIFT_SEGMENTER = {
  sampleRate: 16_000,
  frameMs: 20,
  /** Speech is this far above the room's noise floor, and never quieter than `minDb`. */
  marginDb: 12,
  minDb: -45,
  /** Speech this long opens an utterance; this much audio before it is kept, for the first word. */
  startMs: 90,
  preRollMs: 300,
  /** A pause this long cuts a piece to transcribe now; this long ends the utterance. */
  pieceMs: 250,
  endMs: 500,
  /** Kept after the last speech of a piece, so its last word is whole. */
  tailMs: 150,
  maxPieceMs: 8_000,
  maxUtteranceMs: 20_000,
  /**
   * After speech, a steady sound this far below its loudest part and within `noiseSteadyDb` of one
   * level for `noiseEscapeMs` is the room (a fan, a hum), not speech, and ends the utterance.
   */
  noiseEscapeMs: 750,
  noiseEscapeDb: 10,
  noiseSteadyDb: 6,
} as const;

export type DriftSegment =
  | { readonly kind: "start" }
  | { readonly kind: "piece"; readonly pcm: Float32Array }
  | { readonly kind: "end" };

export function frameDb(frame: Float32Array): number {
  let energy = 0;
  for (const sample of frame) energy += sample * sample;
  const rms = Math.sqrt(energy / Math.max(1, frame.length));
  return rms > 0 ? 20 * Math.log10(rms) : -120;
}

function join(frames: ReadonlyArray<Float32Array>): Float32Array {
  const pcm = new Float32Array(frames.reduce((total, frame) => total + frame.length, 0));
  let at = 0;
  for (const frame of frames) {
    pcm.set(frame, at);
    at += frame.length;
  }
  return pcm;
}

export function createDriftSegmenter(config: typeof DRIFT_SEGMENTER = DRIFT_SEGMENTER) {
  const frameSamples = (config.sampleRate * config.frameMs) / 1_000;
  const frames = (ms: number) => Math.round(ms / config.frameMs);
  let pending = new Float32Array(0);
  let noiseDb = -60;
  let active = false;
  let voicedRun = 0;
  let preRoll: Float32Array[] = [];
  // The piece being gathered, and the frame after its last speech.
  let piece: Float32Array[] = [];
  let pieceVoicedEnd = 0;
  let silent = 0;
  let utteranceFrames = 0;
  let peakDb = -120;
  let steady = 0;
  let steadyLow = 0;
  let steadyHigh = 0;

  const cut = (out: DriftSegment[]) => {
    if (pieceVoicedEnd > 0) {
      const keep = Math.min(piece.length, pieceVoicedEnd + frames(config.tailMs));
      out.push({ kind: "piece", pcm: join(piece.slice(0, keep)) });
    }
    piece = [];
    pieceVoicedEnd = 0;
  };

  const end = (out: DriftSegment[]) => {
    cut(out);
    out.push({ kind: "end" });
    active = false;
    voicedRun = 0;
    preRoll = [];
    silent = 0;
    utteranceFrames = 0;
    peakDb = -120;
    steady = 0;
  };

  // Quiet, steady sound after speech; silence neither extends nor breaks the run.
  const trackSteady = (db: number, voiced: boolean) => {
    if (!voiced) return;
    if (db > peakDb - config.noiseEscapeDb) {
      steady = 0;
      return;
    }
    const low = Math.min(steadyLow, db);
    const high = Math.max(steadyHigh, db);
    if (steady > 0 && high - low <= config.noiseSteadyDb) {
      steadyLow = low;
      steadyHigh = high;
      steady += 1;
    } else {
      steadyLow = db;
      steadyHigh = db;
      steady = 1;
    }
  };

  const frame = (samples: Float32Array, out: DriftSegment[]) => {
    const db = frameDb(samples);
    const voiced = db > Math.max(config.minDb, noiseDb + config.marginDb);
    if (!active) {
      if (!voiced) noiseDb = 0.95 * noiseDb + 0.05 * db;
      preRoll.push(samples);
      if (preRoll.length > frames(config.preRollMs)) preRoll.shift();
      voicedRun = voiced ? voicedRun + 1 : 0;
      peakDb = voiced ? Math.max(peakDb, db) : -120;
      if (voicedRun < frames(config.startMs)) return;
      active = true;
      piece = preRoll;
      pieceVoicedEnd = piece.length;
      preRoll = [];
      silent = 0;
      steady = 0;
      utteranceFrames = piece.length;
      out.push({ kind: "start" });
      return;
    }
    piece.push(samples);
    utteranceFrames += 1;
    if (voiced) {
      peakDb = Math.max(peakDb, db);
      pieceVoicedEnd = piece.length;
    }
    trackSteady(db, voiced);
    const escaped = steady >= frames(config.noiseEscapeMs);
    if (escaped) noiseDb = Math.max(noiseDb, steadyHigh);
    silent = voiced ? 0 : silent + 1;
    if (
      silent >= frames(config.endMs) ||
      escaped ||
      utteranceFrames >= frames(config.maxUtteranceMs)
    ) {
      end(out);
      return;
    }
    if (silent === frames(config.pieceMs) || piece.length >= frames(config.maxPieceMs)) cut(out);
  };

  return {
    /** Feeds 16 kHz mono samples; returns what they completed. */
    push(samples: Float32Array): DriftSegment[] {
      const all = new Float32Array(pending.length + samples.length);
      all.set(pending);
      all.set(samples, pending.length);
      const out: DriftSegment[] = [];
      let at = 0;
      for (; at + frameSamples <= all.length; at += frameSamples)
        frame(all.slice(at, at + frameSamples), out);
      pending = all.slice(at);
      return out;
    },
    /** Ends an open utterance, as when Drift turns off mid-sentence. */
    flush(): DriftSegment[] {
      const out: DriftSegment[] = [];
      if (active) end(out);
      pending = new Float32Array(0);
      return out;
    },
  };
}

const FILLERS = /^(?:u+h+m*|u+m+|h+m+|m+h*m*|a+h+|e+r+m*|o+h+)$/;
// What Whisper-style models write for a short burst of noise.
const SILENCE_PHRASES = new Set([
  "you",
  "thank you",
  "thanks for watching",
  "bye",
  "thank you so much",
]);

/** Text not worth sending: nothing, only fillers, or a model's usual words for a noise. */
export function isEmptyUtterance(text: string, speechMs: number): boolean {
  const words = text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s']/gu, " ")
    .split(/\s+/)
    .filter(Boolean);
  if (words.length === 0) return true;
  if (words.every((word) => FILLERS.test(word))) return true;
  return speechMs < 1_200 && SILENCE_PHRASES.has(words.join(" "));
}
