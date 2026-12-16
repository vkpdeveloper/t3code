// oxlint-disable effecttsgo/global-timers -- imperative WebSocket callbacks own and clear their own deadlines.
import * as Effect from "effect/Effect";
import * as Redacted from "effect/Redacted";
import * as Schema from "effect/Schema";

/**
 * Measured on real speech, Realtime's `gpt-4o-mini-transcribe` returned a committed piece's text
 * in about 0.6 s, against about 1 s for a batch request of any length. Realtime `gpt-transcribe`
 * once returned empty text, so it is not used here.
 */
export const OPENAI_REALTIME_TRANSCRIPTION_MODEL = "gpt-4o-mini-transcribe";
const REALTIME_URL = "wss://api.openai.com/v1/realtime?intent=transcription";
const REALTIME_RATE = 24_000;
const CHUNK_SAMPLES = 4_800;
const CONNECT_TIMEOUT_MS = 15_000;
const TRANSCRIBE_TIMEOUT_MS = 20_000;

export class RealtimeTranscriptionError extends Schema.TaggedError<RealtimeTranscriptionError>()(
  "RealtimeTranscriptionError",
  { reason: Schema.Literals(["rejected-key", "unavailable"]), detail: Schema.String },
) {
  override get message(): string {
    return this.detail;
  }
}

const isRealtimeTranscriptionError = Schema.is(RealtimeTranscriptionError);

const failed = (detail: string, reason: RealtimeTranscriptionError["reason"] = "unavailable") =>
  new RealtimeTranscriptionError({ reason, detail });

export interface RealtimeTranscriptionSettings {
  /** An ISO 639-1 code, or "auto". */
  readonly language: string;
  /** Names and terms the user spells their way, as a hint to the model. */
  readonly words: ReadonlyArray<string>;
}

/** 16 kHz 16-bit samples to the 24 kHz the Realtime API takes, by linear interpolation. */
export function resampleTo24k(samples: Int16Array): Int16Array {
  const out = new Int16Array(Math.floor((samples.length * 3) / 2));
  for (let i = 0; i < out.length; i++) {
    const position = (i * 2) / 3;
    const at = Math.floor(position);
    const fraction = position - at;
    const next = samples[at + 1] ?? samples[at] ?? 0;
    out[i] = Math.round((samples[at] ?? 0) * (1 - fraction) + next * fraction);
  }
  return out;
}

/**
 * One OpenAI Realtime transcription session, kept open so each piece of speech pays only for its
 * transcription. Pieces are committed one at a time and answered in order. A dropped connection
 * reopens on the next piece.
 */
export function makeOpenAIRealtimeTranscriber(
  key: Redacted.Redacted<string>,
  settings: RealtimeTranscriptionSettings,
) {
  let socket: WebSocket | null = null;
  let ready: Promise<WebSocket> | null = null;
  let queue: Promise<unknown> = Promise.resolve();
  let waiting: {
    readonly resolve: (text: string) => void;
    readonly reject: (error: Error) => void;
    itemId: string | null;
  } | null = null;

  const fail = (error: Error) => {
    const pending = waiting;
    waiting = null;
    pending?.reject(error);
  };

  const connect = () =>
    new Promise<WebSocket>((resolve, reject) => {
      const next = new WebSocket(REALTIME_URL, {
        headers: { Authorization: `Bearer ${Redacted.value(key)}` },
      } as unknown as string[]);
      const timer = setTimeout(() => {
        reject(failed("OpenAI did not answer in time."));
        next.close();
      }, CONNECT_TIMEOUT_MS);
      next.onmessage = (event) => {
        const message = JSON.parse(String(event.data)) as {
          type: string;
          item_id?: string;
          transcript?: string;
          error?: { code?: string; message?: string };
        };
        switch (message.type) {
          case "session.created":
            next.send(
              JSON.stringify({
                type: "session.update",
                session: {
                  type: "transcription",
                  audio: {
                    input: {
                      format: { type: "audio/pcm", rate: REALTIME_RATE },
                      transcription: {
                        model: OPENAI_REALTIME_TRANSCRIPTION_MODEL,
                        ...(settings.language === "auto" ? {} : { language: settings.language }),
                        ...(settings.words.length === 0
                          ? {}
                          : { prompt: `Vocabulary: ${settings.words.join(", ")}` }),
                      },
                      // Drift decides where speech ends, so pieces are committed by hand.
                      turn_detection: null,
                    },
                  },
                },
              }),
            );
            return;
          case "session.updated":
            clearTimeout(timer);
            resolve(next);
            return;
          case "input_audio_buffer.committed":
            if (waiting && waiting.itemId === null) waiting.itemId = message.item_id ?? null;
            return;
          case "conversation.item.input_audio_transcription.completed":
            if (waiting && (waiting.itemId === null || waiting.itemId === message.item_id)) {
              const pending = waiting;
              waiting = null;
              pending.resolve(message.transcript ?? "");
            }
            return;
          case "conversation.item.input_audio_transcription.failed":
          case "error": {
            const rejected =
              message.error?.code === "invalid_api_key" ||
              message.error?.code === "insufficient_quota";
            const error = failed(
              message.error?.message ?? "OpenAI could not transcribe that.",
              rejected ? "rejected-key" : "unavailable",
            );
            clearTimeout(timer);
            reject(error);
            fail(error);
            return;
          }
        }
      };
      next.onerror = () => {
        clearTimeout(timer);
        const error = failed("Could not reach OpenAI.");
        reject(error);
        fail(error);
      };
      next.onclose = () => {
        clearTimeout(timer);
        if (socket === next) {
          socket = null;
          ready = null;
        }
        fail(failed("The connection to OpenAI closed."));
      };
      socket = next;
    });

  const open = () => {
    if (ready === null) {
      ready = connect();
      ready.catch(() => {
        ready = null;
      });
    }
    return ready;
  };

  const transcribeNow = async (samples: Int16Array) => {
    const live = await open();
    const audio = resampleTo24k(samples);
    const text = new Promise<string>((resolve, reject) => {
      waiting = { resolve, reject, itemId: null };
    });
    for (let start = 0; start < audio.length; start += CHUNK_SAMPLES) {
      const chunk = audio.slice(start, start + CHUNK_SAMPLES);
      live.send(
        JSON.stringify({
          type: "input_audio_buffer.append",
          audio: Buffer.from(chunk.buffer).toString("base64"),
        }),
      );
    }
    live.send(JSON.stringify({ type: "input_audio_buffer.commit" }));
    let timer: ReturnType<typeof setTimeout> | undefined;
    const deadline = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(failed("OpenAI took too long.")), TRANSCRIBE_TIMEOUT_MS);
    });
    try {
      return await Promise.race([text, deadline]);
    } finally {
      clearTimeout(timer);
      waiting = null;
    }
  };

  return {
    /** Opens the session ahead of the first piece. */
    warm: Effect.tryPromise({
      try: () => open(),
      catch: (cause) =>
        isRealtimeTranscriptionError(cause) ? cause : failed("Could not reach OpenAI."),
    }).pipe(Effect.asVoid),
    transcribe: (samples: Int16Array) =>
      Effect.tryPromise({
        try: () => {
          const run = queue.then(() => transcribeNow(samples));
          queue = run.catch(() => undefined);
          return run;
        },
        catch: (cause) =>
          isRealtimeTranscriptionError(cause) ? cause : failed("OpenAI could not transcribe that."),
      }),
    close: Effect.sync(() => {
      const live = socket;
      socket = null;
      ready = null;
      fail(failed("Transcription stopped."));
      live?.close();
    }),
  };
}

export type OpenAIRealtimeTranscriber = ReturnType<typeof makeOpenAIRealtimeTranscriber>;
