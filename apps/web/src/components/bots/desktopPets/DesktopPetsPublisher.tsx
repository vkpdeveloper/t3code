import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import {
  type BotCalling,
  DEFAULT_RUNTIME_MODE,
  type DesktopPetBubble,
  type DesktopPetOverlayAction,
  type DesktopPetOverlaySnapshot,
  type DesktopPetVisual,
} from "@t3tools/contracts";
import { useNavigate } from "@tanstack/react-router";
import { msg, useGT } from "gt-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { m } from "~/i18n/messages";
import { newMessageId } from "~/lib/utils";
import { updateClientSettings, useClientSettings } from "../../../hooks/useSettings";
import { readAloudController } from "../../../speech/readAloud";
import { useEnvironmentSpeechInput } from "../../../speech/useEnvironmentSpeechInput";
import {
  type EnvironmentBot,
  useBotSessionsNeedYou,
  useEnvironmentBots,
} from "../../../state/bots";
import { readThreadShell, useQuietThreadShell } from "../../../state/entities";
import { useEnvironment, usePrimaryEnvironmentId } from "../../../state/environments";
import { threadEnvironment } from "../../../state/threads";
import { useOrchestrationCommand } from "../../../state/use-orchestration-command";
import { buildThreadRouteParams } from "../../../threadRoutes";
import { DEFAULT_INTERACTION_MODE } from "../../../types";
import { useBotPet } from "../petRegistry";
import { useBotPresence } from "../useBotPresence";
import {
  BRIEF_AWAY_AFTER_SECONDS,
  BRIEF_PRESENCE_POLL_MS,
  CALL_FORGET_MS,
  CALL_SLOW_MS,
  callPhase,
  desktopPetVoice,
  firstParagraph,
  plainReply,
  unseenBrief,
} from "./desktopPetsLogic";

/** What the publisher needs from each bot, reported by one small component per bot. */
interface BotSummary {
  readonly key: string;
  readonly entry: EnvironmentBot;
  readonly machine: string | null;
  readonly visual: DesktopPetVisual;
  readonly state: string;
  readonly status: string;
  readonly flourish: boolean;
  readonly unreadCount: number;
  readonly celebrating: boolean;
  /** It needs the user for a session it watches, not in its own chat. */
  readonly forSession: boolean;
  readonly lastActiveAtMs: number;
  readonly latestRunId: string | null;
  /** Its newest finished reply. */
  readonly line: { readonly id: string; readonly text: string } | null;
}

const petKey = (entry: EnvironmentBot) => `${entry.environmentId}:${entry.bot.id}`;
const READ_ALOUD_PREFIX = "desktop-pet:";
// The morning brief the user last saw on the pet, kept across launches.
const BRIEF_SEEN_KEY = "t3code:desktop-pet:brief-seen:v1";
const spokenBriefs = new Set<string>();
// Names of bots seen this session, so a pet that went away can still be named.
const knownNames = new Map<string, string>();

/**
 * Feeds the desktop pet from the app window, which sees every connected machine's bots, and
 * acts on its clicks: talk to it through the app's own voice input, open a chat, switch or
 * hide it. Renders nothing.
 */
export function DesktopPetsPublisher() {
  const bridge = window.desktopBridge;
  if (bridge?.setPetOverlay === undefined || bridge.onPetOverlayAction === undefined) return null;
  return <DesktopPets />;
}

function DesktopPets() {
  const enabled = useClientSettings((settings) => settings.desktopPetsEnabled);
  const bots = useEnvironmentBots();
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the View menu's Show or Hide Desktop Pet item arrives over IPC
  useEffect(
    () =>
      window.desktopBridge?.onMenuAction((action) => {
        if (action === "toggle-desktop-pets") {
          void updateClientSettings({ desktopPetsEnabled: !enabled });
        }
      }),
    [enabled],
  );
  if (!enabled || bots.length === 0) return <ClosedOverlay />;
  return <MasterPet bots={bots} />;
}

function ClosedOverlay() {
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- tells the desktop to close the pet window
  useEffect(() => {
    void window.desktopBridge?.setPetOverlay?.(CLOSED);
  }, []);
  return null;
}

const CLOSED: DesktopPetOverlaySnapshot = {
  pet: null,
  scale: 1,
  voice: "idle",
  transcript: null,
  voiceError: null,
  speaking: false,
  notice: null,
  bubbles: [],
  relay: null,
  call: null,
  bots: [],
  visitor: null,
};

function MasterPet({ bots }: { readonly bots: ReadonlyArray<EnvironmentBot> }) {
  const gt = useGT();
  const navigate = useNavigate();
  const chosenKey = useClientSettings((settings) => settings.desktopPetKey);
  const scale = useClientSettings((settings) => settings.desktopPetScale);
  const speakReplies = useClientSettings((settings) => settings.petsSpeakReplies);
  const readAloudSettings = useClientSettings((settings) => settings.readAloud);
  const speakBrief = useClientSettings((settings) => settings.petsSpeakBrief);
  const [briefSeen, setBriefSeen] = useState(() => localStorage.getItem(BRIEF_SEEN_KEY));
  // The brief the user was seen back at the computer for.
  const [briefPresent, setBriefPresent] = useState<string | null>(null);
  const primaryEnvironmentId = usePrimaryEnvironmentId();
  const startThreadTurn = useOrchestrationCommand(threadEnvironment.startTurn, {
    reportFailure: false,
  });
  const [summaries, setSummaries] = useState<ReadonlyMap<string, BotSummary>>(new Map());
  const [sending, setSending] = useState(false);
  const [transcript, setTranscript] = useState<string | null>(null);
  const [voiceError, setVoiceError] = useState<string | null>(null);
  // The master's newest reply when the user spoke to it; the next one answers them.
  const [askedAloud, setAskedAloud] = useState<{
    readonly key: string;
    readonly afterLineId: string | null;
    readonly atMs: number;
  } | null>(null);
  const [dismissedCall, setDismissedCall] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const draftRef = useRef("");

  for (const entry of bots) knownNames.set(petKey(entry), entry.bot.name);
  const master =
    bots.find((entry) => petKey(entry) === chosenKey) ??
    bots.find((entry) => entry.environmentId === primaryEnvironmentId) ??
    bots[0]!;
  const masterKey = petKey(master);
  const missingName = chosenKey !== null && chosenKey !== masterKey ? chosenKey : null;

  const voice = useEnvironmentSpeechInput({
    environmentId: master.environmentId,
    ownerKey: "desktop-pet",
    offerSetup: false,
    readDraft: () => ({
      text: draftRef.current,
      selection: { start: draftRef.current.length, end: draftRef.current.length },
    }),
    commitDraft: (text) => {
      draftRef.current = text;
    },
    label: master.bot.name,
  });
  const readAloud = useSyncExternalStore(
    readAloudController.subscribe,
    readAloudController.getSnapshot,
  );
  const speaking =
    readAloud.id?.startsWith(READ_ALOUD_PREFIX) === true &&
    (readAloud.status === "loading" || readAloud.status === "playing");

  const report = useStableCallback((key: string, summary: BotSummary | null) => {
    setSummaries((current) => {
      const next = new Map(current);
      if (summary === null) next.delete(key);
      else next.set(key, summary);
      return next;
    });
  });

  const openBot = (entry: EnvironmentBot) =>
    navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams({
        environmentId: entry.environmentId,
        threadId: entry.bot.threadId,
      }),
    });

  const send = async (text: string) => {
    const message = text.trim();
    if (message === "") {
      setVoiceError(m(msg("I didn't catch that. Click me and try again.")));
      return;
    }
    const shell = readThreadShell(scopeThreadRef(master.environmentId, master.bot.threadId));
    const createdAt = new Date().toISOString();
    setTranscript(message);
    setAskedAloud({
      key: masterKey,
      afterLineId: summaries.get(masterKey)?.line?.id ?? null,
      atMs: Date.parse(createdAt),
    });
    setSending(true);
    const result = await startThreadTurn({
      environmentId: master.environmentId,
      input: {
        threadId: master.bot.threadId,
        message: {
          messageId: newMessageId(),
          role: "user",
          text: message,
          attachments: [],
          context: { version: 1, records: [], source: "desktop-pet" },
        },
        runtimeMode: shell?.runtimeMode ?? DEFAULT_RUNTIME_MODE,
        interactionMode: shell?.interactionMode ?? DEFAULT_INTERACTION_MODE,
        createdAt,
      },
    });
    setSending(false);
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setVoiceError(
        thrownErrorMessage(squashAtomCommandFailure(result), m) ??
          m(msg("Could not send your message.")),
      );
    }
  };

  const talk = async () => {
    setVoiceError(null);
    readAloudController.stop();
    if (voice.blocksSubmission) {
      voice.submitAfterDictation((text) => void send(text));
      return;
    }
    if (!voice.available || voice.setup.open) {
      setVoiceError(m(msg("Set up voice input in Settings first.")));
      await navigate({ to: "/settings/voice" });
      void window.desktopBridge?.revealWindow();
      return;
    }
    draftRef.current = "";
    setTranscript(null);
    await voice.start();
  };

  const own = summaries.get(masterKey) ?? null;
  const others = bots.flatMap((entry) => {
    const summary = summaries.get(petKey(entry));
    return summary === undefined || summary.key === masterKey || entry.bot.muted ? [] : [summary];
  });

  // The master's call to another bot, as its server reports it. The last one stays known after
  // the answer clears it, so the reply it brings can carry that bot.
  const calling = master.bot.calling ?? null;
  const [lastCall, setLastCall] = useState<BotCalling | null>(null);
  if (calling !== null && JSON.stringify(calling) !== JSON.stringify(lastCall)) {
    setLastCall(calling);
  }
  const shownCall = calling ?? lastCall;
  const calleeSummary =
    shownCall === null
      ? undefined
      : [...summaries.values()].find(
          (summary) =>
            summary.key !== masterKey &&
            summary.entry.bot.name.toLowerCase() === shownCall.name.toLowerCase() &&
            (shownCall.machine === undefined
              ? summary.entry.environmentId === master.environmentId
              : summary.machine === shownCall.machine),
        );
  // A bot this window does not see, such as one on a machine it is not connected to.
  const calleePet = useBotPet(master.environmentId, shownCall?.pet ?? master.bot.pet);
  const calleeVisual: DesktopPetVisual | null =
    calleeSummary?.visual ??
    (shownCall?.pet === undefined
      ? null
      : {
          petId: calleePet.id,
          base: calleePet.base,
          overlay: calleePet.overlay,
          fit: calleePet.fit,
        });
  const callId = calling === null ? null : `${calling.name}:${calling.since}`;
  const phase = calling === null ? null : callPhase(calling, nowMs);
  const callName = calling?.name ?? "";
  const callMachine = calling?.machine;
  const call =
    phase === null || phase === "failed" || callId === null || callId === dismissedCall
      ? null
      : {
          id: callId,
          phase,
          visual: calleeVisual,
          text:
            phase === "calling"
              ? callMachine === undefined
                ? gt`Calling ${{ name: callName }}`
                : gt`Calling ${{ name: callName }} on ${{ machine: callMachine }}`
              : phase === "slow"
                ? gt`${{ name: callName }} is still on it. I'll tell you when they're back.`
                : gt`${{ name: callName }} is on it`,
        };
  const callFailure =
    phase !== "failed"
      ? null
      : calling?.reason === "not-found"
        ? gt`I couldn't find ${{ name: callName }}.`
        : calling?.reason === "paused"
          ? gt`${{ name: callName }} is paused.`
          : calling?.reason === "unreachable" && callMachine !== undefined
            ? gt`${{ machine: callMachine }} is asleep. I couldn't reach ${{ name: callName }}.`
            : gt`I couldn't reach ${{ name: callName }}.`;
  const callSinceMs = calling === null ? null : Date.parse(calling.since);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a call changes how it reads after 45 seconds and is forgotten after 10 minutes
  useEffect(() => {
    if (callSinceMs === null) return;
    const elapsed = nowMs - callSinceMs;
    const next = [CALL_SLOW_MS, CALL_FORGET_MS].find((at) => at > elapsed);
    if (next === undefined) return;
    const timer = window.setTimeout(() => setNowMs(Date.now()), next - elapsed + 50);
    return () => window.clearTimeout(timer);
  }, [callSinceMs, nowMs]);

  // Other bots that need the user, oldest first; plain news from them is a badge only.
  const needing = others
    .filter((summary) => summary.status === "needs-you")
    .toSorted((left, right) => left.lastActiveAtMs - right.lastActiveAtMs);
  const withNews = others.filter((summary) => summary.unreadCount > 0);
  const firstNeeding = needing[0];
  const relayText =
    firstNeeding === undefined
      ? null
      : needing.length === 1
        ? firstNeeding.forSession
          ? gt`${{ name: firstNeeding.entry.bot.name }} needs an answer`
          : gt`${{ name: firstNeeding.entry.bot.name }} needs you`
        : needing.length === 2
          ? gt`${{ first: firstNeeding.entry.bot.name }} and ${{ second: needing[1]!.entry.bot.name }} need you`
          : gt`${{ first: firstNeeding.entry.bot.name }} and ${{ count: needing.length - 1 }} others need you`;
  const relayFrom = firstNeeding ?? withNews[0];
  const relay =
    relayFrom === undefined
      ? null
      : {
          id: needing.map((summary) => summary.key).join(","),
          text: relayText,
          count: needing.length > 0 ? needing.length : withNews.length,
          openKey: relayFrom.key,
          visual: relayFrom.visual,
        };

  const line = own?.line ?? null;
  const brief = unseenBrief(master.bot.recentRuns, own?.latestRunId ?? null, briefSeen, nowMs);
  const readIdle = window.desktopBridge?.getSystemIdleSeconds;
  const briefShown =
    brief !== null &&
    brief.ready &&
    line !== null &&
    (readIdle === undefined || briefPresent === brief.runId);
  const awaitingPresence = brief?.ready === true && !briefShown ? brief.runId : null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- holds the morning brief until the desktop reports the user back at the keyboard or mouse
  useEffect(() => {
    if (awaitingPresence === null || readIdle === undefined) return;
    let cancelled = false;
    const check = () =>
      void readIdle().then(
        (seconds) => {
          if (!cancelled && seconds < BRIEF_AWAY_AFTER_SECONDS) setBriefPresent(awaitingPresence);
        },
        () => {
          if (!cancelled) setBriefPresent(awaitingPresence);
        },
      );
    check();
    const timer = window.setInterval(check, BRIEF_PRESENCE_POLL_MS);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [awaitingPresence, readIdle]);
  const answersVoice =
    line !== null && askedAloud?.key === masterKey && line.id !== askedAloud.afterLineId;
  const bubbles: Array<DesktopPetBubble> = [];
  if (missingName !== null) {
    const name = knownNames.get(missingName);
    bubbles.push({
      id: `notice:${missingName}`,
      text:
        name === undefined
          ? gt`Your pet is away. I'm filling in.`
          : gt`${{ name }} is away. I'm filling in.`,
      reply: false,
      from: null,
      openKey: masterKey,
      messageId: null,
    });
  }
  if (relay?.text != null) {
    bubbles.push({
      id: `relay:${relay.id}`,
      text: relay.text,
      reply: false,
      from: { name: relayFrom!.entry.bot.name, visual: relay.visual },
      openKey: relay.openKey,
      messageId: null,
    });
  }
  // While the master and another bot talk, that bot's pet comes over: the one it asked, or one
  // asking it.
  const masterMachine = own?.machine ?? null;
  const caller = [...summaries.values()].find((summary) => {
    const theirs = summary.entry.bot.calling;
    return (
      summary.key !== masterKey &&
      theirs !== undefined &&
      theirs.phase !== "failed" &&
      theirs.name.toLowerCase() === master.bot.name.toLowerCase() &&
      (theirs.machine === undefined
        ? summary.entry.environmentId === master.environmentId
        : theirs.machine === masterMachine)
    );
  });
  const visitor =
    call !== null && calleeVisual !== null
      ? { id: `asked:${call.id}`, name: callName, visual: calleeVisual, asks: false }
      : caller?.entry.bot.calling !== undefined
        ? {
            id: `asks:${caller.key}:${caller.entry.bot.calling.since}`,
            name: caller.entry.bot.name,
            visual: caller.visual,
            asks: true,
          }
        : null;
  const calleeFrom =
    shownCall === null || calleeVisual === null
      ? null
      : { name: shownCall.name, visual: calleeVisual };
  if (call?.phase === "slow") {
    bubbles.push({
      id: `call-slow:${call.id}`,
      text: call.text,
      reply: false,
      from: calleeFrom,
      openKey: calleeSummary?.key ?? masterKey,
      messageId: null,
    });
  }
  if (callFailure !== null) {
    bubbles.push({
      id: `call-failed:${callId}`,
      text: callFailure,
      reply: false,
      from: calleeFrom,
      openKey: masterKey,
      messageId: null,
    });
  }
  // A brief waits, unshown, until it is ready and the user is back.
  if (line !== null && (brief === null || briefShown)) {
    bubbles.push({
      ...(briefShown ? { brief: true } : {}),
      id: line.id,
      text: line.text,
      reply: answersVoice,
      // An answer it got from another bot carries that bot in its corner.
      from:
        answersVoice &&
        lastCall !== null &&
        askedAloud !== null &&
        Date.parse(lastCall.since) >= askedAloud.atMs - 1_000
          ? calleeFrom
          : null,
      openKey: masterKey,
      messageId: line.id,
    });
  }

  const voicePhase = desktopPetVoice(voice.state.phase);
  const snapshot: DesktopPetOverlaySnapshot = {
    pet:
      own === null
        ? null
        : {
            key: masterKey,
            name: master.bot.name,
            visual: own.visual,
            // It plays another bot's need when it has nothing of its own going on.
            ...(relay?.text != null && (own.status === "idle" || own.status === "sleeping")
              ? { state: "needs-you", status: "needs-you", flourish: false }
              : call !== null
                ? { state: "calling", status: "calling", flourish: false }
                : visitor?.asks === true
                  ? { state: "answering", status: "answering", flourish: false }
                  : callFailure !== null
                    ? { state: "oops", status: "oops", flourish: false }
                    : {
                        state: own.state,
                        status: own.status,
                        flourish: own.flourish,
                        celebrating: own.celebrating,
                      }),
            unreadCount: own.unreadCount,
          },
    visitor,
    scale,
    voice: sending ? "sending" : (voicePhase ?? "idle"),
    transcript,
    voiceError: voiceError ?? (voice.state.phase === "error" ? voice.state.error : null),
    speaking,
    notice: null,
    bubbles,
    relay,
    call,
    bots: bots.map((entry) => {
      const machine = summaries.get(petKey(entry))?.machine ?? null;
      const spansMachines = new Set(bots.map((bot) => bot.environmentId)).size > 1;
      return {
        key: petKey(entry),
        label:
          spansMachines && machine !== null
            ? gt`${{ name: entry.bot.name }} on ${{ machine }}`
            : entry.bot.name,
      };
    }),
  };
  const serialized = JSON.stringify(snapshot);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- publishes the desktop pet over IPC only when what it shows changes
  useEffect(() => {
    void window.desktopBridge?.setPetOverlay?.(JSON.parse(serialized) as DesktopPetOverlaySnapshot);
  }, [serialized]);

  const onAction = useStableCallback((action: DesktopPetOverlayAction) => {
    switch (action.kind) {
      case "hide":
        void updateClientSettings({ desktopPetsEnabled: false });
        return;
      case "switch":
        if (voice.blocksSubmission) voice.cancel();
        void updateClientSettings({ desktopPetKey: action.key });
        return;
      case "scale":
        void updateClientSettings({ desktopPetScale: Math.min(Math.max(action.scale, 0.25), 4) });
        return;
      case "stop-speaking":
        readAloudController.stop();
        return;
      case "dismiss-call":
        setDismissedCall(call?.id ?? null);
        return;
      case "brief-seen":
        if (brief === null) return;
        localStorage.setItem(BRIEF_SEEN_KEY, brief.runId);
        setBriefSeen(brief.runId);
        if (readAloud.id === `${READ_ALOUD_PREFIX}brief:${brief.runId}`) readAloudController.stop();
        return;
      case "voice":
        void talk();
        return;
      case "open": {
        const entry = bots.find((candidate) => petKey(candidate) === action.key);
        if (entry !== undefined) void openBot(entry);
      }
    }
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop pet's clicks arrive over IPC
  useEffect(() => window.desktopBridge?.onPetOverlayAction?.(onAction), [onAction]);

  const spokenReply = answersVoice && speakReplies ? line : null;
  const spokenId = spokenReply?.id ?? null;
  const spokenText = spokenReply === null ? null : firstParagraph(spokenReply.text);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reads the answer to a desktop voice message aloud when the user asked for that
  useEffect(() => {
    if (spokenId === null || spokenText === null || readAloudSettings.provider === "off") return;
    void readAloudController.start(
      `${READ_ALOUD_PREFIX}${spokenId}`,
      spokenText,
      readAloudSettings,
    );
  }, [spokenId, spokenText, readAloudSettings]);

  const spokenBriefId = briefShown && speakBrief ? brief.runId : null;
  const spokenBriefText = spokenBriefId === null || line === null ? null : line.text;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reads the morning brief aloud once when the pet shows it
  useEffect(() => {
    if (spokenBriefId === null || spokenBriefText === null || spokenBriefs.has(spokenBriefId)) {
      return;
    }
    // Without a read-aloud voice set up, the system's speech is used if it has one.
    if (readAloudSettings.provider === "off" && !("speechSynthesis" in window)) return;
    spokenBriefs.add(spokenBriefId);
    void readAloudController.start(
      `${READ_ALOUD_PREFIX}brief:${spokenBriefId}`,
      spokenBriefText,
      readAloudSettings.provider === "off"
        ? { ...readAloudSettings, provider: "system" }
        : readAloudSettings,
    );
  }, [spokenBriefId, spokenBriefText, readAloudSettings]);

  return bots.map((entry) => (
    <BotReport key={petKey(entry)} entry={entry} petKey={petKey(entry)} report={report} />
  ));
}

function BotReport({
  entry,
  petKey: key,
  report,
}: {
  readonly entry: EnvironmentBot;
  readonly petKey: string;
  readonly report: (key: string, summary: BotSummary | null) => void;
}) {
  const { ref, pet, state, status, reacting, unreadCount, celebrating } = useBotPresence(entry, {
    hovered: false,
  });
  const shell = useQuietThreadShell(ref);
  const forSession = useBotSessionsNeedYou(entry);
  const machine = useEnvironment(entry.environmentId)?.label ?? null;
  const message = shell?.source.latestVisibleMessage ?? null;
  // A reply still streaming is not a line yet, so the pet is not resent every token.
  const text =
    message?.role === "assistant" && status !== "talking" ? plainReply(message.text) : "";
  const summary = {
    key,
    machine,
    visual: {
      petId: pet.id,
      base: pet.base,
      overlay: pet.overlay,
      fit: pet.fit,
      ...(pet.moods === undefined ? {} : { moods: pet.moods }),
    },
    state,
    status,
    // A reaction or win animates like a flourish, and a stroll waits for it the same way.
    flourish: reacting,
    unreadCount,
    celebrating,
    forSession,
    lastActiveAtMs: Date.parse(shell?.updatedAt ?? entry.bot.updatedAt),
    latestRunId: shell?.latestRun?.runId ?? null,
    line: message === null || text === "" ? null : { id: message.id, text },
  };
  const serialized = JSON.stringify(summary);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- hands this bot's state to the desktop pet publisher
  useEffect(() => {
    report(key, { ...(JSON.parse(serialized) as Omit<BotSummary, "entry">), entry });
  }, [key, serialized, entry, report]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- drops this bot when it goes
  useEffect(() => () => report(key, null), [key, report]);
  return null;
}
