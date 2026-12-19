import { getMessages, msg } from "gt-react";

import { requestMicrophone } from "../../speech/requestMicrophone";
import workletUrl from "../../speech/pcmWorklet.ts?worker&url";
import { createDriftSegmenter, isEmptyUtterance } from "./driftSegmenter";

export interface DriftListenerInput {
  readonly microphoneId: string;
  /** One piece of speech, 16 kHz mono, to text through the user's own voice choice. */
  readonly transcribe: (pcm: Float32Array) => Promise<string>;
  readonly onLevel: (level: number) => void;
  /** The user started or stopped talking. */
  readonly onHearing: (hearing: boolean) => void;
  /** What the open utterance's pieces said so far, or null between utterances. */
  readonly onPartial: (text: string | null) => void;
  readonly onUtterance: (text: string) => void;
  readonly onError: (message: string) => void;
}

interface Utterance {
  readonly texts: Array<string | null>;
  readonly pieces: Array<Promise<string>>;
  samples: number;
}

/**
 * Drift's microphone, open only while Drift is on. Speech is cut into utterances; each piece is
 * transcribed the moment a short pause ends it, so only the last piece is left when the user stops.
 * Utterances are delivered in the order they were said.
 */
export async function startDriftListener(
  input: DriftListenerInput,
  signal: AbortSignal,
): Promise<() => void> {
  const stream = await requestMicrophone(input.microphoneId, signal);
  const context = new AudioContext();
  let closed = false;
  const segmenter = createDriftSegmenter();
  let utterance: Utterance | null = null;
  let delivered: Promise<void> = Promise.resolve();

  const partial = (current: Utterance) => {
    const said: string[] = [];
    for (const text of current.texts) {
      if (text === null) break;
      if (text !== "") said.push(text);
    }
    input.onPartial(said.length === 0 ? null : said.join(" "));
  };

  const handle = (pcm: Float32Array) => {
    for (const segment of segmenter.push(pcm)) {
      if (segment.kind === "start") {
        utterance = { texts: [], pieces: [], samples: 0 };
        input.onHearing(true);
      } else if (segment.kind === "piece" && utterance !== null) {
        const current = utterance;
        const index = current.pieces.length;
        current.samples += segment.pcm.length;
        current.texts.push(null);
        const text = input.transcribe(segment.pcm).then(
          (said) => said.trim(),
          () => "",
        );
        current.pieces.push(text);
        void text.then((said) => {
          current.texts[index] = said;
          if (utterance === current) partial(current);
        });
      } else if (segment.kind === "end" && utterance !== null) {
        const finished = utterance;
        utterance = null;
        input.onHearing(false);
        delivered = delivered.then(async () => {
          const texts = await Promise.all(finished.pieces);
          if (closed) return;
          const said = texts.filter(Boolean).join(" ").trim();
          input.onPartial(null);
          if (!isEmptyUtterance(said, finished.samples / 16)) input.onUtterance(said);
        });
      }
    }
  };

  try {
    await context.audioWorklet.addModule(workletUrl);
    const m = await getMessages();
    signal.throwIfAborted();
    const node = new AudioWorkletNode(context, "t3-pcm-capture", { channelCount: 1 });
    node.port.onmessage = ({ data }: MessageEvent<Float32Array | number | "stopped">) => {
      if (closed || data === "stopped") return;
      if (typeof data === "number") input.onLevel(data);
      else handle(data);
    };
    node.onprocessorerror = () => input.onError(m(msg("Microphone processing failed.")));
    for (const track of stream.getTracks())
      track.addEventListener("ended", () => input.onError(m(msg("The microphone disconnected."))), {
        once: true,
      });
    context.createMediaStreamSource(stream).connect(node);
    // The processor emits silence, keeping the graph running without playing the microphone.
    node.connect(context.destination);
    await context.resume();
    // oxlint-disable-next-line unicorn/require-post-message-target-origin -- AudioWorklet MessagePorts do not accept a target origin
    node.port.postMessage("start");
  } catch (error) {
    stream.getTracks().forEach((track) => track.stop());
    void context.close();
    throw error;
  }

  // Turning Drift off drops what was being said; nothing is sent while it is off.
  return () => {
    closed = true;
    stream.getTracks().forEach((track) => track.stop());
    void context.close();
    input.onLevel(0);
    input.onPartial(null);
    if (utterance !== null) input.onHearing(false);
    utterance = null;
  };
}
