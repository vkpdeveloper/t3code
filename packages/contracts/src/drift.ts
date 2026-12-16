import * as Schema from "effect/Schema";

import { TrimmedNonEmptyString } from "./baseSchemas.ts";
import { ModelSelection } from "./modelSelection.ts";
import { SpeechTranscriptionOptions } from "./speech.ts";

/**
 * Drift's own agent session, which is no T3 thread. `off`: no session. `starting`: the agent is
 * opening. `idle`: open and waiting for the user. `working`: a request is running.
 */
export const DriftPhase = Schema.Literals(["off", "starting", "idle", "working"]);
export type DriftPhase = typeof DriftPhase.Type;

/** One thing the user said to Drift, newest last. */
export const DriftRequest = Schema.Struct({
  id: Schema.String,
  said: Schema.String,
  /** The agent's last words on it, once it has any. */
  reply: Schema.NullOr(Schema.String),
  status: Schema.Literals(["working", "done", "stopped", "failed", "ignored"]),
  at: Schema.String,
});
export type DriftRequest = typeof DriftRequest.Type;

/** `auto` finds the emptiest part of the screen, away from the pointer and the pill. */
export const DriftScreenPosition = Schema.Literals([
  "auto",
  "top-left",
  "top",
  "top-right",
  "left",
  "center",
  "right",
  "bottom-left",
  "bottom",
  "bottom-right",
]);
/** Screen points from the main display's top-left, the frame Computer Use reports. */
export const DriftScreenPoint = Schema.Struct({ x: Schema.Finite, y: Schema.Finite });

/** What Drift's agent put on the user's screen. Each show has a new `id`. */
export const DriftScreen = Schema.Struct({
  id: Schema.String,
  text: Schema.NullOr(Schema.String),
  /** Times the default size, or with `fill` times the size that fills the screen's width. */
  scale: Schema.Finite,
  fill: Schema.Boolean,
  position: DriftScreenPosition,
  point: Schema.NullOr(DriftScreenPoint),
});
export type DriftScreen = typeof DriftScreen.Type;

export const DriftState = Schema.Struct({
  phase: DriftPhase,
  error: Schema.NullOr(Schema.String),
  recent: Schema.Array(DriftRequest),
  screen: Schema.NullOr(DriftScreen),
});
export type DriftState = typeof DriftState.Type;

const DRIFT_SAY_MAX_LENGTH = 4_000;

export const DriftStartInput = Schema.Struct({
  modelSelection: ModelSelection,
  /** Set when the user's voice goes to OpenAI: Drift then keeps a Realtime session open for it. */
  openAIRealtime: Schema.NullOr(SpeechTranscriptionOptions),
});
export type DriftStartInput = typeof DriftStartInput.Type;

export const DriftSayInput = Schema.Struct({
  text: TrimmedNonEmptyString.check(Schema.isMaxLength(DRIFT_SAY_MAX_LENGTH)),
});
export type DriftSayInput = typeof DriftSayInput.Type;

export const DriftStopInput = Schema.Struct({});
export const DriftEndInput = Schema.Struct({});
export const DriftSubscribeInput = Schema.Struct({});

/** At most 20 s of 16 kHz 16-bit mono speech, base64. */
const DRIFT_TRANSCRIBE_MAX_BASE64 = 900_000;

/** One piece of speech for OpenAI's Realtime transcription, which Drift keeps open while it is on. */
export const DriftTranscribeInput = Schema.Struct({
  pcm16Base64: Schema.String.check(Schema.isMaxLength(DRIFT_TRANSCRIBE_MAX_BASE64)),
  options: SpeechTranscriptionOptions,
});
export type DriftTranscribeInput = typeof DriftTranscribeInput.Type;

export const DriftTranscribeResult = Schema.Struct({ text: Schema.String });

export const DriftErrorReason = Schema.Literals(["off", "unavailable", "failed"]);

export class DriftError extends Schema.TaggedError<DriftError>()("DriftError", {
  reason: DriftErrorReason,
  detail: Schema.String,
}) {
  override get message(): string {
    return this.detail;
  }
}
