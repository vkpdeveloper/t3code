import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import type {
  DriftAction,
  DriftOverlayState,
  EnvironmentId,
  RunId,
  ScopedThreadRef,
  UploadChatAttachment,
} from "@t3tools/contracts";
import { useNavigate } from "@tanstack/react-router";
import { msg, useGT } from "gt-react";
import { useEffect, useRef, useState } from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { useScratchProject } from "~/hooks/useScratchProject";
import { m } from "~/i18n/messages";
import { newMessageId, newThreadId } from "~/lib/utils";
import { useClientSettings } from "../../hooks/useSettings";
import { useEnvironmentSpeechInput } from "../../speech/useEnvironmentSpeechInput";
import { readThreadShell, useThreadShell } from "../../state/entities";
import { usePrimaryEnvironmentId } from "../../state/environments";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { useOrchestrationCommand } from "../../state/use-orchestration-command";
import { useBotModelChoices } from "../bots/BotModelField";
import {
  driftDay,
  readDriftThreadPointer,
  reusableDriftThread,
  writeDriftThreadPointer,
} from "./driftThread";
import { setDriftShortcutRegistered, useDriftShortcutState } from "./driftShortcutState";

const ERROR_SHOWN_MS = 3_000;

/**
 * Drift in the desktop app: holds its global shortcut while it is on, listens with the app's own
 * voice input, and sends what the user said to today's Drift thread, where it runs on Computer
 * Use. Renders nothing; the desktop draws the pill.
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
  const on = enabled && environmentId !== null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- registers the global shortcut with the desktop, which reports whether it got it
  useEffect(() => {
    let current = true;
    void window.desktopBridge!.setDriftShortcut!(on && !suspended ? shortcut : null)
      .then((registered) => {
        if (current && !suspended) setDriftShortcutRegistered(on ? registered : null);
      })
      .catch(() => {
        if (current) setDriftShortcutRegistered(false);
      });
    return () => {
      current = false;
    };
  }, [on, suspended, shortcut]);
  return on ? <DriftSession environmentId={environmentId} /> : null;
}

function DriftSession({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  const navigate = useNavigate();
  const modelSelection = useClientSettings((settings) => settings.driftModelSelection);
  const { defaultSelection } = useBotModelChoices(environmentId);
  const { openScratchProject } = useScratchProject();
  const startTurn = useOrchestrationCommand(threadEnvironment.startTurn, { reportFailure: false });
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, { reportFailure: false });
  const draftRef = useRef("");
  // The screen as the user started talking; it goes with what they say.
  const screenRef = useRef<UploadChatAttachment | null>(null);
  const [threadRef, setThreadRef] = useState<ScopedThreadRef | null>(null);
  // A request is on its way until its run shows up in the thread.
  const [pending, setPending] = useState<{ readonly runBefore: RunId | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const shell = useThreadShell(threadRef);
  const voice = useEnvironmentSpeechInput({
    environmentId,
    ownerKey: "drift",
    offerSetup: false,
    readsActivity: false,
    label: gt`Drift`,
    readDraft: () => ({
      text: draftRef.current,
      selection: { start: draftRef.current.length, end: draftRef.current.length },
    }),
    commitDraft: (text) => {
      draftRef.current = text;
    },
  });

  // A recording that fails, such as without microphone access, says why in the pill too.
  const voiceError = voice.state.phase === "error" ? voice.state.error : null;
  const shownError = error ?? voiceError;
  const cancelVoice = voice.cancel;

  if (pending !== null && shell?.latestRun != null && shell.latestRun.runId !== pending.runBefore)
    setPending(null);
  const working = pending !== null || (shell !== null && isThreadWorking(shell));
  const phase: DriftOverlayState["phase"] =
    shownError !== null
      ? "error"
      : voice.blocksSubmission || voice.preparing
        ? "listening"
        : working
          ? "working"
          : "hidden";

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop draws the pill from this state
  useEffect(() => {
    void window.desktopBridge?.setDriftOverlay?.({ phase, error: shownError });
  }, [phase, shownError]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the pill goes away when Drift stops
  useEffect(
    () => () => void window.desktopBridge?.setDriftOverlay?.({ phase: "hidden", error: null }),
    [],
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- an error shows in the pill for a moment, then the pill goes and a failed recording is let go
  useEffect(() => {
    if (shownError === null) return;
    const timer = window.setTimeout(() => {
      setError(null);
      cancelVoice();
    }, ERROR_SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [shownError, cancelVoice]);

  const send = async (spoken: string) => {
    const text = spoken.trim();
    const screen = screenRef.current;
    screenRef.current = null;
    if (text === "") {
      setError(m(msg("Didn't catch that")));
      return;
    }
    const selection = modelSelection ?? defaultSelection;
    if (selection === null) {
      setError(m(msg("Choose a model for Drift in Settings")));
      return;
    }
    const now = new Date();
    const pointer = readDriftThreadPointer();
    const existing =
      pointer === null
        ? null
        : reusableDriftThread(
            pointer,
            environmentId,
            readThreadShell(scopeThreadRef(environmentId, pointer.threadId)),
            now,
          );
    const threadId = existing ?? newThreadId();
    const ref = scopeThreadRef(environmentId, threadId);
    const current = readThreadShell(ref);
    if (current === null || !isThreadWorking(current))
      setPending({ runBefore: current?.latestRun?.runId ?? null });
    setThreadRef(ref);
    const project = existing === null ? await openScratchProject(environmentId) : null;
    if (existing === null && project === null) {
      setPending(null);
      return;
    }
    const result = await startTurn({
      environmentId,
      input: {
        threadId,
        message: {
          messageId: newMessageId(),
          role: "user",
          text,
          attachments: screen === null ? [] : [screen],
          context: { version: 1, records: [], source: "drift" },
        },
        modelSelection: selection,
        // Nobody is there to approve each step, and every step is on Computer Use.
        runtimeMode: "full-access",
        interactionMode: "default",
        createdAt: now.toISOString(),
        ...(project === null
          ? {}
          : {
              bootstrap: {
                createThread: {
                  projectId: project.id,
                  title: m(
                    msg`Drift ${{ date: now.toLocaleDateString(undefined, { month: "short", day: "numeric" }) }}`,
                  ),
                  modelSelection: selection,
                  runtimeMode: "full-access",
                  interactionMode: "default",
                  branch: null,
                  worktreePath: null,
                  createdAt: now.toISOString(),
                  toolOverrides: { computerUseOnly: true },
                },
              },
            }),
      },
    });
    if (result._tag === "Failure") {
      setPending(null);
      if (!isAtomCommandInterrupted(result))
        setError(
          thrownErrorMessage(squashAtomCommandFailure(result), m) ??
            m(msg("Could not send that to Drift")),
        );
      return;
    }
    if (existing === null) writeDriftThreadPointer({ environmentId, threadId, day: driftDay(now) });
  };

  const openVoiceSettings = useStableCallback(async () => {
    voice.setup.setOpen(false);
    setError(m(msg("Set up voice input first")));
    await navigate({ to: "/settings/voice" });
    void window.desktopBridge?.revealWindow();
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a first press that finds no speech model downloaded opens Voice settings, where the download is, since Drift draws no setup dialog
  useEffect(() => {
    if (voice.setup.open) void openVoiceSettings();
  }, [voice.setup.open, openVoiceSettings]);

  const act = useStableCallback(async (action: DriftAction) => {
    if (action.kind === "screen") {
      screenRef.current = {
        type: "image",
        name: "screen.jpg",
        mimeType: action.mimeType,
        sizeBytes: action.sizeBytes,
        dataUrl: action.dataUrl,
      };
      return;
    }
    if (action.kind === "stop") {
      if (voice.blocksSubmission || voice.preparing) {
        voice.cancel();
        screenRef.current = null;
        return;
      }
      setPending(null);
      if (threadRef !== null && working)
        await interrupt({ environmentId, input: { threadId: threadRef.threadId } });
      return;
    }
    if (voice.blocksSubmission) {
      voice.submitAfterDictation((text) => void send(text));
      return;
    }
    if (!voice.available || voice.setup.open) {
      await openVoiceSettings();
      return;
    }
    setError(null);
    draftRef.current = "";
    screenRef.current = null;
    await voice.start();
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the shortcut and the pill's stop button arrive over IPC
  useEffect(() => window.desktopBridge?.onDriftAction?.((action) => void act(action)), [act]);
  return null;
}
