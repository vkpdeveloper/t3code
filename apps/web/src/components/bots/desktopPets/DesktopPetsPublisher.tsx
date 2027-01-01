import { useAtomValue } from "@effect/atom-react";
import { botChatRequest } from "@t3tools/client-runtime/bot-notices";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import { parseScopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { BotCalling } from "@t3tools/contracts/bot";
import type { UploadChatAttachment } from "@t3tools/contracts/chatAttachment";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type {
  DesktopPetBubble,
  DesktopPetOverlayAction,
  DesktopPetOverlaySnapshot,
  DesktopPetScreenCapture,
  DesktopPetVisual,
} from "@t3tools/contracts/ipc";
import { DEFAULT_RUNTIME_MODE } from "@t3tools/contracts/providerPolicy";
import { useNavigate } from "@tanstack/react-router";
import { msg, useGT, useMessages } from "gt-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { newMessageId } from "~/lib/utils";
import { updateClientSettings, useClientSettings } from "../../../hooks/useSettings";
import { readAloudController } from "../../../speech/readAloud";
import { useEnvironmentSpeechInput } from "../../../speech/useEnvironmentSpeechInput";
import type { EnvironmentBot } from "../../../state/botEntries";
import { botEntryKey, botStatuses, useEnvironmentBots } from "../../../state/bots";
import { readThreadShell, useQuietThreadShell } from "../../../state/entities";
import { serverEnvironment } from "../../../state/server";
import { useAtomCommand } from "../../../state/use-atom-command";
import { useEnvironment, usePrimaryEnvironmentId } from "../../../state/environments";
import { threadEnvironment } from "../../../state/threads";
import { useOrchestrationCommand } from "../../../state/use-orchestration-command";
import { buildThreadRouteParams } from "../../../threadRoutes";
import { DEFAULT_INTERACTION_MODE } from "../../../types";
import { useBotOkCards } from "../BotOkCard";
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
  petSpeaksUp,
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
  /** Its newest finished reply; `read` once the user has seen it in its chat. */
  readonly line: { readonly id: string; readonly text: string; readonly read: boolean } | null;
  /** Its newest finished message, whatever it answers: what a click on the pet shows. */
  readonly said: { readonly text: string; readonly at: string } | null;
}

const petKey = (entry: EnvironmentBot) => `${entry.environmentId}:${entry.bot.id}`;
const READ_ALOUD_PREFIX = "desktop-pet:";
// The morning brief the user last saw on the pet, kept across launches.
const BRIEF_SEEN_KEY = "t3code:desktop-pet:brief-seen:v1";
const spokenBriefs = new Set<string>();
// Names of bots seen this session, so a pet that went away can still be named.
const knownNames = new Map<string, string>();

const screenImage = (capture: DesktopPetScreenCapture): UploadChatAttachment => ({
  type: "image",
  name: "screen.jpg",
  mimeType: capture.mimeType,
  sizeBytes: capture.sizeBytes,
  dataUrl: capture.dataUrl,
});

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
  const m = useMessages();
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
  const master =
    bots.find((entry) => petKey(entry) === chosenKey) ??
    bots.find((entry) => entry.environmentId === primaryEnvironmentId) ??
    bots[0]!;
  const masterKey = petKey(master);
  const startThreadTurn = useOrchestrationCommand(threadEnvironment.startTurn, {
    reportFailure: false,
  });
  const respondToUserInput = useOrchestrationCommand(threadEnvironment.respondToUserInput, {
    reportFailure: false,
  });
  // The question its chat waits on, when typing can answer it.
  const chatRequest = botChatRequest(master.environmentId, master.bot);
  const question =
    chatRequest?.ask?.kind === "question" && chatRequest.ask.freeText === true
      ? chatRequest.ask
      : null;
  const watchThread = useAtomCommand(serverEnvironment.watchBotThread, { reportFailure: false });
  const [handedOver, setHandedOver] = useState<{
    readonly id: string;
    readonly text: string;
  } | null>(null);
  const setScreenWatch = useAtomCommand(serverEnvironment.setBotScreenWatch, {
    reportFailure: false,
  });
  const persistAttachments = useAtomCommand(serverEnvironment.persistChatAttachments, {
    reportFailure: false,
  });
  const sendGlance = useAtomCommand(serverEnvironment.sendBotScreenGlance, {
    reportFailure: false,
  });
  const answerOk = useAtomCommand(serverEnvironment.answerBotOk, { reportFailure: false });
  const canAnswerOk = useAtomValue(
    serverEnvironment.answerBotOk.permissionAtom(master.environmentId),
  );
  const waitingCard = useBotOkCards(
    master.bot.pendingOks === 0 ? null : scopeThreadRef(master.environmentId, master.bot.threadId),
  ).find((card) => card.answeredAt === null);
  const [summaries, setSummaries] = useState<ReadonlyMap<string, BotSummary>>(new Map());
  const [sending, setSending] = useState(false);
  const [transcript, setTranscript] = useState<string | null>(null);
  const [voiceError, setVoiceError] = useState<string | null>(null);
  // The master's newest reply when the user wrote or spoke to it; the next one answers them.
  const [asked, setAsked] = useState<{
    readonly key: string;
    readonly afterLineId: string | null;
    readonly atMs: number;
    readonly spoken: boolean;
  } | null>(null);
  const [dismissedCall, setDismissedCall] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const draftRef = useRef("");
  // The screen as it was when the user started talking; it goes with what they say.
  const askedScreenRef = useRef<UploadChatAttachment | null>(null);

  for (const entry of bots) knownNames.set(petKey(entry), entry.bot.name);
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

  const send = async (
    text: string,
    attachments: ReadonlyArray<UploadChatAttachment> = [],
    spoken = false,
  ) => {
    const message = text.trim();
    if (message === "") {
      setVoiceError(m(msg("I didn't catch that. Hold me and try again.")));
      return;
    }
    const shell = readThreadShell(scopeThreadRef(master.environmentId, master.bot.threadId));
    const createdAt = new Date().toISOString();
    setTranscript(message);
    setAsked({
      key: masterKey,
      afterLineId: summaries.get(masterKey)?.line?.id ?? null,
      atMs: Date.parse(createdAt),
      spoken,
    });
    setSending(true);
    const { environmentId } = master;
    const { threadId } = master.bot;
    const result =
      question !== null && attachments.length === 0
        ? await respondToUserInput({
            environmentId,
            input: {
              threadId,
              requestId: question.requestId,
              answers: { [question.questionId]: message },
            },
          })
        : await startThreadTurn({
            environmentId,
            input: {
              threadId,
              message: {
                messageId: newMessageId(),
                role: "user",
                text: message,
                attachments: [...attachments],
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

  const answerCard = async (cardId: string, approve: boolean) => {
    setVoiceError(null);
    const result = await answerOk({
      environmentId: master.environmentId,
      input: { botId: master.bot.id, cardId, approve },
    });
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setVoiceError(
        thrownErrorMessage(squashAtomCommandFailure(result), m) ??
          (approve ? m(msg("Could not do it")) : m(msg("Could not answer"))),
      );
    }
  };

  const watching = master.bot.screenWatch !== undefined;
  // What the pet saw. A look the user asked for goes into the chat like a screenshot they sent,
  // so the bot answers there and the pet says it; a picture taken as they start talking waits for
  // their words; a look while watching is a quiet glance.
  const showScreen = async (capture: DesktopPetScreenCapture) => {
    const image = screenImage(capture);
    if (capture.trigger === "ask") {
      askedScreenRef.current = image;
      return;
    }
    if (capture.trigger === "click") {
      const where =
        capture.windowTitle === "" ? capture.appName : `${capture.appName}: ${capture.windowTitle}`;
      const ask =
        where === ""
          ? m(msg("Look at my screen. What do you see, and can you help?"))
          : m(msg`Look at my screen (${{ where }}). What do you see, and can you help?`);
      await send(ask, [image]);
      return;
    }
    const stored = await persistAttachments({
      environmentId: master.environmentId,
      input: { threadId: master.bot.threadId, messageId: newMessageId(), attachments: [image] },
    });
    if (stored._tag !== "Success") return;
    await sendGlance({
      environmentId: master.environmentId,
      input: {
        botId: master.bot.id,
        attachments: stored.value.attachments,
        appName: capture.appName.slice(0, 200).trim(),
        windowTitle: capture.windowTitle.slice(0, 300).trim(),
        ...(capture.accessibleText === null
          ? {}
          : { windowText: capture.accessibleText.slice(0, 6_000) }),
        trigger: "change",
      },
    });
  };

  /** The thread row under a dropped pet, if it landed on one in the sidebar. */
  const threadAtPoint = (drop: {
    readonly x: number;
    readonly y: number;
    readonly width: number;
  }) => {
    const scale = drop.width > 0 ? window.innerWidth / drop.width : 1;
    const row = document
      .elementFromPoint(drop.x * scale, drop.y * scale)
      ?.closest("[data-thread-item]")
      ?.getAttribute("data-thread-item");
    return row == null ? null : parseScopedThreadKey(row);
  };

  /** A thread the pet was dropped on goes to its bot to watch, and the pet says so. */
  const handOver = async (target: ScopedThreadRef) => {
    const result = await watchThread({
      environmentId: master.environmentId,
      input: {
        botId: master.bot.id,
        threadId: target.threadId,
        ...(target.environmentId === master.environmentId
          ? {}
          : { environmentId: target.environmentId }),
        watching: true,
      },
    });
    const title = readThreadShell(target)?.title ?? null;
    setHandedOver({
      id: `handed:${newMessageId()}`,
      text:
        result._tag === "Success"
          ? title === null
            ? m(msg("I'll keep an eye on that one."))
            : m(msg`I'll keep an eye on ${{ title }}.`)
          : m(msg("I couldn't take that one.")),
    });
  };

  const talk = async () => {
    setVoiceError(null);
    readAloudController.stop();
    if (voice.blocksSubmission) {
      voice.submitAfterDictation((text) => {
        const screen = askedScreenRef.current;
        askedScreenRef.current = null;
        void send(text, screen === null ? [] : [screen], true);
      });
      return;
    }
    if (!voice.available || voice.destinationDisconnected || voice.setup.open) {
      setVoiceError(m(msg("Set up voice input in Settings first.")));
      await navigate({ to: "/settings/voice" });
      void window.desktopBridge?.revealWindow();
      return;
    }
    draftRef.current = "";
    askedScreenRef.current = null;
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
  const answersUser = line !== null && asked?.key === masterKey && line.id !== asked.afterLineId;
  const bubbles: Array<DesktopPetBubble> = [];
  if (handedOver !== null) {
    bubbles.push({
      id: handedOver.id,
      text: handedOver.text,
      reply: false,
      from: null,
      openKey: masterKey,
      messageId: null,
    });
  }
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
      reply: answersUser,
      // An answer it got from another bot carries that bot in its corner.
      from:
        answersUser &&
        lastCall !== null &&
        asked !== null &&
        Date.parse(lastCall.since) >= asked.atMs - 1_000
          ? calleeFrom
          : null,
      openKey: masterKey,
      messageId: line.id,
      ...(line.read ? { read: true } : {}),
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
            watching,
            chat: {
              text: (question === null ? null : chatRequest?.detail) ?? own.said?.text ?? null,
              messageId: own.said?.at ?? null,
              card:
                waitingCard === undefined || !canAnswerOk
                  ? null
                  : {
                      id: waitingCard.id,
                      title: waitingCard.title,
                      detail: waitingCard.detail ?? null,
                    },
            },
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
        // Put away, the pet cannot see the screen, so it stops watching too.
        if (watching) {
          void setScreenWatch({
            environmentId: master.environmentId,
            input: { botId: master.bot.id, on: false },
          });
        }
        void updateClientSettings({ desktopPetsEnabled: false });
        return;
      case "watch":
        void setScreenWatch({
          environmentId: master.environmentId,
          input: { botId: master.bot.id, on: !watching },
        });
        return;
      case "screen":
        void showScreen(action.capture);
        return;
      case "look":
        return;
      case "open-settings":
        void navigate({ to: "/settings/pet" });
        return;
      case "drop": {
        const target = threadAtPoint(action);
        if (target === null) return;
        if (
          target.environmentId === master.environmentId &&
          target.threadId === master.bot.threadId
        )
          return;
        void handOver(target);
        return;
      }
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
      case "reply":
        if (action.key !== masterKey) return;
        setVoiceError(null);
        void send(action.text);
        return;
      case "answer-ok":
        if (action.key === masterKey) void answerCard(action.cardId, action.approve);
        return;
      case "open": {
        const entry = bots.find((candidate) => petKey(candidate) === action.key);
        if (entry !== undefined) void openBot(entry);
      }
    }
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop pet's clicks arrive over IPC
  useEffect(() => window.desktopBridge?.onPetOverlayAction?.(onAction), [onAction]);

  const spokenReply = answersUser && asked?.spoken === true && speakReplies ? line : null;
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
  const { ref, pet, state, status, reacting, unreadCount, celebrating, lastVisitedAt } =
    useBotPresence(entry, { hovered: false });
  const shell = useQuietThreadShell(ref);
  const forSession = useAtomValue(botStatuses.sessionsNeedYouAtom(botEntryKey(entry)));
  const machine = useEnvironment(entry.environmentId)?.label ?? null;
  const { lastReply } = entry.bot;
  const latestRunId = shell?.latestRun?.runId ?? null;
  const said = lastReply === undefined || status === "talking" ? null : lastReply;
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
    latestRunId,
    // A reply still being written is not a line yet, so the pet is not resent every token. A
    // reply to something typed in a chat stays in that chat; the pet says what it was asked
    // through the pet, and what the bot brings up on its own.
    line:
      said === null ||
      said.answers === "chat" ||
      (said.answers === "self" && !petSpeaksUp(entry.bot, latestRunId, Date.parse(said.at)))
        ? null
        : {
            id: said.at,
            text: said.text,
            read: lastVisitedAt != null && Date.parse(lastVisitedAt) >= Date.parse(said.at),
          },
    said: said === null ? null : { text: said.text, at: said.at },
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
