import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { DriftAction, DriftOverlayState } from "@t3tools/contracts/ipc";
import { useNavigate } from "@tanstack/react-router";
import { type M, msg, useMessages } from "gt-react";
import { useEffect, useRef, useState } from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { useClientSettings } from "../../hooks/useSettings";
import { chooseRecordingMicrophone } from "../../speech/browserMicrophones";
import { useVoiceTranscriptionDestination } from "../../speech/useEnvironmentSpeechInput";
import { bindAudioGrant } from "../../speech/voiceConsent";
import { driftEnvironment, useDriftState } from "../../state/drift";
import { usePrimaryEnvironmentId } from "../../state/environments";
import { useAtomCommand } from "../../state/use-atom-command";
import { useBotModelChoices } from "../bots/BotModelField";
import { startDriftListener } from "./driftListener";
import { setDriftShortcutRegistered, useDriftShortcutState } from "./driftShortcutState";
import { driftSpeechOptions, makeDriftTranscriber, usesOpenAIRealtime } from "./driftTranscription";

const ERROR_SHOWN_MS = 4_000;

/**
 * Drift in the desktop app: holds its global shortcut while it is on in Settings. The shortcut
 * turns Drift on: it listens until turned off, and each thing the user says goes to Drift's agent
 * session on the server at once. Renders nothing; the desktop draws the pill.
 */
export function DriftController() {
  const bridge = window.desktopBridge;
  if (
    bridge?.setDriftShortcut === undefined ||
    bridge.setDriftOverlay === undefined ||
    bridge.onDriftAction === undefined
  )
    return null;
  return <DriftShortcut />;
}

function DriftShortcut() {
  const enabled = useClientSettings((settings) => settings.driftEnabled);
  const shortcut = useClientSettings((settings) => settings.driftShortcut);
  const { suspended } = useDriftShortcutState();
  const environmentId = usePrimaryEnvironmentId();
  const available = enabled && environmentId !== null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- registers the global shortcut with the desktop, which reports whether it got it
  useEffect(() => {
    let current = true;
    void window.desktopBridge!.setDriftShortcut!(available && !suspended ? shortcut : null)
      .then((registered) => {
        if (current && !suspended) setDriftShortcutRegistered(available ? registered : null);
      })
      .catch(() => {
        if (current) setDriftShortcutRegistered(false);
      });
    return () => {
      current = false;
    };
  }, [available, suspended, shortcut]);
  return available ? <DriftSession environmentId={environmentId} /> : null;
}

interface Listening {
  readonly abort: AbortController;
  close: () => void;
}

const failureText = (result: AtomCommandResult<unknown, unknown>, fallback: string, m: M) =>
  result._tag === "Success" || isAtomCommandInterrupted(result)
    ? null
    : (thrownErrorMessage(squashAtomCommandFailure(result), m) ?? fallback);

function DriftSession({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const navigate = useNavigate();
  const m = useMessages();
  const settings = useClientSettings();
  const { defaultSelection } = useBotModelChoices(environmentId);
  const destination = useVoiceTranscriptionDestination();
  const server = useDriftState(environmentId);
  const start = useAtomCommand(driftEnvironment.start, { reportFailure: false });
  const say = useAtomCommand(driftEnvironment.say, { reportFailure: false });
  const end = useAtomCommand(driftEnvironment.end, { reportFailure: false });
  const transcribe = useAtomCommand(driftEnvironment.transcribe, { reportFailure: false });
  const [on, setOn] = useState(false);
  const [hearing, setHearing] = useState(false);
  const [partial, setPartial] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const listening = useRef<Listening | null>(null);
  // Utterances wait for the session to open, then go in the order they were said.
  const queue = useRef<Promise<boolean>>(Promise.resolve(false));

  // A session that failed to start, or whose agent stopped, says why while Drift is on.
  const serverError = on && server?.phase === "off" ? server.error : null;
  const shownError = error ?? serverError;
  const phase: DriftOverlayState["phase"] = !on
    ? "hidden"
    : shownError !== null
      ? "error"
      : server?.phase === "working"
        ? "working"
        : server?.phase === "starting"
          ? "starting"
          : "listening";

  const screen = on ? (server?.screen ?? null) : null;

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop draws the pill and screen from this state
  useEffect(() => {
    void window.desktopBridge?.setDriftOverlay?.({
      phase,
      hearing,
      partial,
      error: shownError,
      screen,
    });
  }, [phase, hearing, partial, shownError, screen]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- an error shows in the pill for a moment
  useEffect(() => {
    if (error === null) return;
    const timer = window.setTimeout(() => setError(null), ERROR_SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [error]);

  const openVoiceSettings = async () => {
    setError(m(msg("Set up voice input first")));
    await navigate({ to: "/settings/voice" });
    void window.desktopBridge?.revealWindow();
  };

  const turnOff = useStableCallback(async () => {
    const current = listening.current;
    listening.current = null;
    current?.abort.abort();
    current?.close();
    setOn(false);
    setHearing(false);
    setPartial(null);
    queue.current = Promise.resolve(false);
    await end({ environmentId, input: {} });
  });

  const turnOn = useStableCallback(async () => {
    const modelSelection = settings.driftModelSelection ?? defaultSelection;
    if (modelSelection === null) {
      setError(m(msg("Choose a model for Drift in Settings")));
      return;
    }
    const grantId = destination.grantId;
    const options = driftSpeechOptions(settings);
    const pieceToText =
      grantId === null
        ? null
        : makeDriftTranscriber({
            destination: {
              environmentId: destination.environmentId,
              prepared: destination.prepared,
              ...(destination.onDevice === true ? { onDevice: true } : {}),
              ...(destination.cloudProvider === undefined
                ? {}
                : { cloudProvider: destination.cloudProvider }),
              ...(destination.cloudModel === undefined
                ? {}
                : { cloudModel: destination.cloudModel }),
            },
            driftEnvironmentId: environmentId,
            options,
            hasAudioConsent: bindAudioGrant(grantId),
            transcribeRealtime: async (pcm16Base64) => {
              const result = await transcribe({ environmentId, input: { pcm16Base64, options } });
              if (result._tag === "Success") return result.value.text;
              throw new Error(failureText(result, "", m) ?? "");
            },
          });
    if (pieceToText === null) {
      await openVoiceSettings();
      return;
    }
    setError(null);
    setOn(true);
    const realtime = usesOpenAIRealtime(destination, environmentId);
    queue.current = start({
      environmentId,
      input: { modelSelection, openAIRealtime: realtime ? options : null },
    }).then((result) => result._tag === "Success");
    const abort = new AbortController();
    const current: Listening = { abort, close: () => {} };
    listening.current = current;
    try {
      current.close = await startDriftListener(
        {
          microphoneId: await chooseRecordingMicrophone(),
          transcribe: pieceToText,
          onLevel: (level) => window.desktopBridge?.setDriftLevel?.(level),
          onHearing: setHearing,
          onPartial: setPartial,
          onError: setError,
          onUtterance: (text) => {
            queue.current = queue.current.then(async (ready) => {
              if (!ready || listening.current !== current) return ready;
              const result = await say({ environmentId, input: { text } });
              const failed = failureText(result, m(msg("Could not send that to Drift")), m);
              if (failed !== null) setError(failed);
              return ready;
            });
          },
        },
        abort.signal,
      );
      if (listening.current !== current) current.close();
    } catch (cause) {
      if (listening.current !== current) return;
      setError(
        cause instanceof Error && cause.message !== ""
          ? cause.message
          : m(msg("Drift could not use the microphone")),
      );
      await turnOff();
    }
  });

  const act = useStableCallback(async (action: DriftAction) => {
    if (action.kind === "stop" || on) {
      await turnOff();
      return;
    }
    await turnOn();
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the shortcut and the pill's stop button arrive over IPC
  useEffect(() => window.desktopBridge?.onDriftAction?.((action) => void act(action)), [act]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- turning Drift off in Settings lets go of the microphone and the session
  useEffect(() => () => void turnOff(), [turnOff]);
  return null;
}
