import type { PreparedConnection } from "@t3tools/client-runtime/connection";
import { transcribeCloudPcm, transcribeEnvironmentPcm } from "@t3tools/client-runtime/voice-input";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ClientSettings } from "@t3tools/contracts/settings";
import type {
  CloudSpeechModelId,
  CloudSpeechProvider,
  SpeechTranscriptionOptions,
} from "@t3tools/contracts/speech";
import { resolveSpeechVocabulary } from "@t3tools/shared/speech";

import { readAppleSpeechLocales, resolveAppleSpeechLocale } from "../../speech/appleSpeech";
import { runEnvironmentSpeech } from "../../speech/runEnvironmentSpeech";

/** The user's Voice choice, as `useVoiceTranscriptionDestination` reports it. */
export interface DriftVoiceDestination {
  readonly environmentId: EnvironmentId | null;
  readonly prepared: PreparedConnection | null;
  readonly onDevice?: boolean;
  readonly cloudProvider?: CloudSpeechProvider;
  readonly cloudModel?: CloudSpeechModelId;
}

/** Dictation's options for a recording, without a draft's project words or cleanup. */
export function driftSpeechOptions(settings: ClientSettings): SpeechTranscriptionOptions {
  const { speechCustomWords, speechHints } = resolveSpeechVocabulary({
    personal: settings.speechCustomWords,
    project: [],
  });
  return {
    speechLanguage: settings.speechLanguage,
    speechTranslateToEnglish: settings.speechTranslateToEnglish,
    speechCustomWords,
    ...(speechHints.length > 0 ? { speechHints } : {}),
    speechRemoveFillerWords: settings.speechRemoveFillerWords,
    speechSilenceFiltering: settings.speechSilenceFiltering,
  };
}

/** Whether Drift's server keeps an OpenAI Realtime session for this voice choice. */
export function usesOpenAIRealtime(
  destination: DriftVoiceDestination,
  driftEnvironmentId: EnvironmentId,
): boolean {
  return destination.cloudProvider === "openai" && destination.environmentId === driftEnvironmentId;
}

const bytes = (pcm: Float32Array) => new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength);

function pcm16Base64(pcm: Float32Array): string {
  const samples = new Int16Array(pcm.length);
  for (let i = 0; i < pcm.length; i++) {
    const sample = Math.max(-1, Math.min(1, pcm[i]!));
    samples[i] = Math.round(sample < 0 ? sample * 32_768 : sample * 32_767);
  }
  let binary = "";
  const raw = new Uint8Array(samples.buffer);
  for (let i = 0; i < raw.length; i += 0x8000)
    binary += String.fromCharCode(...raw.subarray(i, i + 0x8000));
  return btoa(binary);
}

/**
 * Turns one piece of speech into text the way the user's Voice settings say: OpenAI through Drift's
 * open Realtime session, another provider or a local model through its usual request, or Apple
 * Speech on this Mac. Null when that choice cannot transcribe here.
 */
export function makeDriftTranscriber(input: {
  readonly destination: DriftVoiceDestination;
  readonly driftEnvironmentId: EnvironmentId;
  readonly options: SpeechTranscriptionOptions;
  readonly hasAudioConsent: () => boolean;
  readonly transcribeRealtime: (pcm16Base64: string) => Promise<string>;
}): ((pcm: Float32Array) => Promise<string>) | null {
  const { destination, options, hasAudioConsent } = input;
  if (destination.onDevice) {
    const appleSpeech = window.desktopBridge?.appleSpeech;
    if (!appleSpeech) return null;
    const system = window.desktopBridge?.getPreferredSystemLanguages?.() ?? [];
    let locale: Promise<string> | null = null;
    return async (pcm) => {
      locale ??= appleSpeech
        .prepare(
          resolveAppleSpeechLocale(readAppleSpeechLocales(), options.speechLanguage, system) ??
            navigator.language,
        )
        .then((prepared) => {
          if (!prepared.ok) throw new Error("Apple Speech is not available here.");
          return prepared.value;
        });
      const result = await appleSpeech.transcribe({ locale: await locale, pcm: bytes(pcm) });
      if (!result.ok) throw new Error("Apple Speech could not transcribe.");
      return result.value;
    };
  }
  const prepared = destination.prepared;
  if (prepared === null) return null;
  if (usesOpenAIRealtime(destination, input.driftEnvironmentId))
    return (pcm) => input.transcribeRealtime(pcm16Base64(pcm));
  const provider = destination.cloudProvider;
  if (provider !== undefined)
    return (pcm) =>
      runEnvironmentSpeech(
        transcribeCloudPcm(
          prepared,
          provider,
          bytes(pcm),
          options,
          hasAudioConsent,
          destination.cloudModel,
        ),
      ).then((result) => result.text);
  return (pcm) =>
    runEnvironmentSpeech(
      transcribeEnvironmentPcm(prepared, bytes(pcm), options, hasAudioConsent),
    ).then((result) => result.text);
}
