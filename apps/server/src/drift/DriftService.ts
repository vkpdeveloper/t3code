import {
  MessageId,
  ProjectId,
  type ProviderTurnId,
  type RunAttemptId,
  type RunId,
  ProviderSessionId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import {
  DriftError,
  type DriftRequest,
  type DriftScreen,
  type DriftState,
  type DriftStartInput,
  type DriftTranscribeInput,
} from "@t3tools/contracts/drift";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import type {
  OrchestrationV2AppThread,
  OrchestrationV2ProviderThread,
} from "@t3tools/contracts/orchestrationV2";
import * as HttpClient from "effect/http/HttpClient";
import { modelSelectionsEqual } from "@t3tools/shared/model";
import { cloudSpeechLanguages, effectiveSpeechLanguage } from "@t3tools/shared/speech";
import * as IdAllocator from "@t3tools/provider-core/server/IdAllocator";
import * as McpProviderSessions from "@t3tools/provider-core/server/McpProviderSessions";
import type * as ProviderAdapter from "@t3tools/provider-core/server/ProviderAdapter";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Deferred from "effect/Deferred";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as Exit from "effect/Exit";
import * as Fiber from "effect/Fiber";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Scope from "effect/Scope";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as SubscriptionRef from "effect/SubscriptionRef";

import * as ComputerUse from "../computer/ComputerUse.ts";
import * as ServerConfig from "../config.ts";
import { agentTools } from "../mcp/resolveAgentTools.ts";
import * as McpSessionRegistry from "../mcp/McpSessionRegistry.ts";
import * as ProviderAdapterRegistry from "../orchestration-v2/ProviderAdapterRegistry.ts";
import * as CloudSpeech from "../speech/CloudSpeech.ts";
import { applySpeechAliases, speechRecognitionWords } from "../speech/customWords.ts";
import { removeSpeechFillerWords } from "../speech/fillerWords.ts";
import {
  makeOpenAIRealtimeTranscriber,
  type OpenAIRealtimeTranscriber,
} from "../speech/OpenAIRealtimeTranscription.ts";
import { driftPrompt } from "./driftInstructions.ts";
import { askJev } from "./jev.ts";

const RECENT_LIMIT = 10;
const IDLE_CLOSE = "10 minutes";
const STOP_WORDS = /^(?:stop|stop it|cancel|never ?mind)[.!]?$/i;

/**
 * What `drift_show` asks for. A null `text` shows the last text again. `scale` multiplies the size
 * of what is shown now, or was last; new text without it starts at the default size.
 */
export interface DriftShow {
  readonly text: string | null;
  readonly scale: number | null;
  readonly fill: boolean;
  readonly position: DriftScreen["position"] | null;
  readonly point: DriftScreen["point"];
  readonly seconds: number;
}

const MIN_SCALE = 0.25;
const MAX_SCALE = 20;
const clampScale = (scale: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));

export class DriftService extends Context.Service<
  DriftService,
  {
    readonly state: Stream.Stream<DriftState>;
    /** Opens Drift's agent session, so the first request does not wait for it. */
    readonly start: (input: DriftStartInput) => Effect.Effect<void, DriftError>;
    /** One utterance: starts a turn when idle, steers the running one otherwise. */
    readonly say: (text: string) => Effect.Effect<void, DriftError>;
    readonly stop: Effect.Effect<void>;
    readonly end: Effect.Effect<void>;
    /** A piece of speech through OpenAI's Realtime transcription, kept open while Drift is on. */
    readonly transcribe: (input: DriftTranscribeInput) => Effect.Effect<string, DriftError>;
    /** `drift_show`: puts text on the user's screen for a while, or takes it down with null. */
    readonly show: (show: DriftShow | null) => Effect.Effect<void, DriftError>;
  }
>()("t3/drift/DriftService") {}

interface Turn {
  readonly runId: RunId;
  readonly attemptId: RunAttemptId;
  readonly providerTurnId: Deferred.Deferred<ProviderTurnId>;
  /** The same id, once known, for matching events without waiting. */
  knownProviderTurnId: ProviderTurnId | null;
  /** The request that started it; the others steered it. */
  readonly startedBy: string;
  readonly requestIds: Array<string>;
  reply: string | null;
  stopped: boolean;
}

interface Live {
  readonly scope: Scope.Closeable;
  readonly runtime: ProviderAdapter.ProviderAdapterSessionRuntime;
  readonly providerThread: OrchestrationV2ProviderThread;
  readonly appThread: OrchestrationV2AppThread;
  readonly modelSelection: ModelSelection;
  readonly runtimePolicy: ProviderAdapter.ProviderAdapterRuntimePolicy;
  readonly realtime: OpenAIRealtimeTranscriber | null;
  instructed: boolean;
  runOrdinal: number;
  turn: Turn | null;
}

const failure = (reason: DriftError["reason"], detail: string) =>
  new DriftError({ reason, detail });

const make = Effect.gen(function* () {
  const registry = yield* ProviderAdapterRegistry.ProviderAdapterRegistryV2;
  const mcpSessions = yield* McpProviderSessions.McpProviderSessions;
  const mcpRegistry = yield* McpSessionRegistry.McpSessionRegistry;
  const computerUse = yield* Effect.serviceOption(ComputerUse.ComputerUse);
  const cloudSpeech = yield* CloudSpeech.CloudSpeech;
  const config = yield* ServerConfig.ServerConfig;
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const http = yield* HttpClient.HttpClient;
  const random = yield* SecureRandom.SecureRandom;
  const uuid = random.uuidV4().pipe(Effect.orDie);
  const serviceScope = yield* Effect.scope;

  const stateRef = yield* SubscriptionRef.make<DriftState>({
    phase: "off",
    error: null,
    recent: [],
    screen: null,
  });
  const update = (change: (state: DriftState) => DriftState) =>
    SubscriptionRef.update(stateRef, change);
  const setRequest = (id: string, change: Partial<DriftRequest>) =>
    update((state) => ({
      ...state,
      recent: state.recent.map((request) =>
        request.id === id ? { ...request, ...change } : request,
      ),
    }));

  let live: Live | null = null;
  /** The last start's input until `end`, so a session closed for idling reopens on the next word. */
  let resumeWith: DriftStartInput | null = null;
  // Pieces of speech are transcribed in parallel, and each may reopen an idle session.
  const opening = yield* Semaphore.make(1);
  let idleTimer: Effect.Effect<void> = Effect.void;
  let screenTimer: Effect.Effect<void> = Effect.void;
  /** What was shown last, so "bigger" can grow it again after it went away. */
  let lastShown: Omit<DriftScreen, "id"> | null = null;
  let requestCount = 0;

  const clearScreen = Effect.gen(function* () {
    yield* screenTimer;
    screenTimer = Effect.void;
    yield* update((state) => ({ ...state, screen: null }));
  });

  const setScreen = Effect.fn("DriftService.setScreen")(function* (show: DriftShow) {
    const last = lastShown;
    const again = show.text === null;
    const text = show.text ?? last?.text ?? null;
    const point = show.point ?? (again ? (last?.point ?? null) : null);
    if (text === null && point === null)
      return yield* failure("failed", "Nothing was shown yet, so give `text`.");
    // Scaling and showing again start from the size on screen; new text starts at the default.
    const from = (again || show.scale !== null) && last !== null ? last : { scale: 1, fill: false };
    const size = show.fill
      ? { fill: true, scale: clampScale(show.scale ?? 1) }
      : { fill: from.fill, scale: clampScale(from.scale * (show.scale ?? 1)) };
    const content = {
      text,
      ...size,
      position: show.position ?? (again ? (last?.position ?? "auto") : "auto"),
      point,
    };
    lastShown = content;
    yield* screenTimer;
    screenTimer = Effect.void;
    const id = yield* uuid;
    yield* update((state) => ({ ...state, screen: { id, ...content } }));
    const fiber = yield* Effect.sleep(Duration.seconds(show.seconds)).pipe(
      Effect.andThen(
        update((state) => (state.screen?.id === id ? { ...state, screen: null } : state)),
      ),
      Effect.forkIn(serviceScope),
    );
    screenTimer = Fiber.interrupt(fiber).pipe(Effect.asVoid);
  });

  const close = Effect.fn("DriftService.close")(function* () {
    const current = live;
    live = null;
    yield* idleTimer;
    idleTimer = Effect.void;
    yield* clearScreen;
    if (current === null) return;
    if (current.realtime !== null) yield* current.realtime.close;
    yield* mcpRegistry.revokeThread(current.appThread.id);
    yield* mcpSessions.clear(current.appThread.id);
    yield* Scope.close(current.scope, Exit.void);
  });

  /** A session nobody spoke to for a while lets its agent process go. */
  const armIdleClose = Effect.fn("DriftService.armIdleClose")(function* () {
    yield* idleTimer;
    const fiber = yield* Effect.sleep(IDLE_CLOSE).pipe(
      Effect.andThen(close()),
      Effect.andThen(update((state) => ({ ...state, phase: "off" }))),
      Effect.forkIn(serviceScope),
    );
    idleTimer = Fiber.interrupt(fiber).pipe(Effect.asVoid);
  });

  const endTurn = Effect.fn("DriftService.endTurn")(function* (
    current: Live,
    status: "completed" | "interrupted" | "cancelled" | "failed",
  ) {
    const turn = current.turn;
    if (turn === null) return;
    current.turn = null;
    const outcome: DriftRequest["status"] =
      status === "completed" ? "done" : status === "failed" ? "failed" : "stopped";
    for (const id of turn.requestIds) {
      const request = (yield* SubscriptionRef.get(stateRef)).recent.find(
        (entry) => entry.id === id,
      );
      if (request?.status === "working") yield* setRequest(id, { status: outcome });
    }
    yield* update((state) => ({ ...state, phase: live === current ? "idle" : state.phase }));
    yield* armIdleClose();
  });

  // Follows the agent's events: which provider turn a request runs as, its reply, and its end.
  const follow = (current: Live) =>
    current.runtime.events.pipe(
      Stream.runForEach((event) =>
        Effect.gen(function* () {
          const turn = current.turn;
          if (turn === null) return;
          if (event.type === "provider_turn.updated") {
            if (event.providerTurn.runAttemptId === turn.attemptId) {
              turn.knownProviderTurnId = event.providerTurn.id;
              yield* Deferred.succeed(turn.providerTurnId, event.providerTurn.id);
            }
            return;
          }
          if (event.type === "message.updated") {
            const message = event.message;
            if (message.role !== "assistant" || message.runId !== turn.runId) return;
            const text = message.text.trim();
            if (text === "") return;
            turn.reply = text;
            for (const id of turn.requestIds) yield* setRequest(id, { reply: text });
            return;
          }
          if (event.type === "turn.terminal") {
            if (turn.knownProviderTurnId !== event.providerTurnId) return;
            if (event.status === "failed")
              yield* update((state) => ({ ...state, error: event.failure.message }));
            yield* endTurn(current, event.status);
          }
        }),
      ),
      Effect.catchCause((cause) =>
        Effect.logWarning("Drift's agent session ended", { cause }).pipe(
          Effect.andThen(
            live === current
              ? close().pipe(
                  Effect.andThen(
                    update((state) => ({
                      ...state,
                      phase: "off",
                      error: "Drift's agent stopped. Press the shortcut to start it again.",
                    })),
                  ),
                )
              : Effect.void,
          ),
        ),
      ),
    );

  const open = Effect.fn("DriftService.open")(function* (input: DriftStartInput) {
    const cua = Option.isSome(computerUse) ? yield* computerUse.value.mcpServer : undefined;
    if (cua === undefined)
      return yield* failure("unavailable", "Set up Computer Use in Settings > Drift first.");
    const adapter = yield* registry
      .get(input.modelSelection.instanceId)
      .pipe(
        Effect.mapError(() =>
          failure("unavailable", "Drift's model is not available. Choose another in Settings."),
        ),
      );
    const cwd = path.join(config.baseDir, "drift");
    yield* fileSystem.makeDirectory(cwd, { recursive: true }).pipe(Effect.ignore);
    const sessionKey = yield* uuid;
    // Only the adapter and MCP plumbing see this id; no T3 thread exists for Drift.
    const threadId = ThreadId.make(`drift:${sessionKey}`);
    const providerSessionId = ProviderSessionId.make(`provider-session:drift:${sessionKey}`);
    const runtimePolicy: ProviderAdapter.ProviderAdapterRuntimePolicy = {
      runtimeMode: "full-access",
      interactionMode: "default",
      cwd,
    };
    const credential = yield* mcpRegistry.issue({
      threadId,
      providerInstanceId: input.modelSelection.instanceId,
      browserToolsAvailable: false,
      capabilities: new Set(["drift"]),
    });
    yield* mcpSessions.set({ ...credential.config, tools: agentTools([cua], [], []) });
    const scope = yield* Scope.make();
    const opened = yield* Effect.gen(function* () {
      const runtime = yield* adapter
        .openSession({
          threadId,
          providerSessionId,
          modelSelection: input.modelSelection,
          runtimePolicy,
        })
        .pipe(Effect.provideService(Scope.Scope, scope));
      const providerThread = yield* runtime.ensureThread({
        threadId,
        title: "Drift",
        modelSelection: input.modelSelection,
        runtimePolicy,
        providerSessionId,
      });
      return { runtime, providerThread };
    }).pipe(
      Effect.onError(() =>
        Scope.close(scope, Exit.void).pipe(
          Effect.andThen(mcpRegistry.revokeThread(threadId)),
          Effect.andThen(mcpSessions.clear(threadId)),
        ),
      ),
      Effect.mapError((cause) =>
        failure("failed", `Drift's agent could not start: ${cause.message}`),
      ),
    );
    const now = yield* DateTime.now;
    const appThread: OrchestrationV2AppThread = {
      createdBy: "user",
      creationSource: "server",
      id: threadId,
      projectId: ProjectId.make("drift"),
      title: "Drift",
      providerInstanceId: input.modelSelection.instanceId,
      modelSelection: input.modelSelection,
      runtimeMode: runtimePolicy.runtimeMode,
      interactionMode: runtimePolicy.interactionMode,
      branch: null,
      worktreePath: null,
      activeProviderThreadId: opened.providerThread.id,
      lineage: { parentThreadId: null, relationshipToParent: null, rootThreadId: threadId },
      forkedFrom: null,
      createdAt: now,
      updatedAt: now,
      archivedAt: null,
      settledOverride: null,
      settledAt: null,
      lastVisitedAt: null,
      deletedAt: null,
    };
    const speech = input.openAIRealtime;
    const realtime =
      speech === null
        ? null
        : yield* cloudSpeech.apiKey("openai").pipe(
            Effect.map((key) =>
              makeOpenAIRealtimeTranscriber(key, {
                language: effectiveSpeechLanguage(cloudSpeechLanguages, speech.speechLanguage),
                words: speechRecognitionWords(
                  speech.speechHints,
                  speech.speechCustomWords.map(({ term }) => term),
                ),
              }),
            ),
            Effect.orElseSucceed(() => null),
          );
    const current: Live = {
      scope,
      runtime: opened.runtime,
      providerThread: opened.providerThread,
      appThread,
      modelSelection: input.modelSelection,
      runtimePolicy,
      realtime,
      instructed: false,
      runOrdinal: 0,
      turn: null,
    };
    yield* follow(current).pipe(Effect.forkIn(scope));
    if (realtime !== null) yield* realtime.warm.pipe(Effect.ignore, Effect.forkIn(scope));
    return current;
  });

  const start: DriftService["Service"]["start"] = Effect.fn("DriftService.start")(function* (
    input,
  ) {
    resumeWith = input;
    if (
      live !== null &&
      modelSelectionsEqual(live.modelSelection, input.modelSelection) &&
      (live.realtime !== null) === (input.openAIRealtime !== null)
    )
      return;
    yield* close();
    yield* update((state) => ({ ...state, phase: "starting", error: null }));
    const opened = yield* open(input).pipe(
      Effect.tapError((error) =>
        update((state) => ({ ...state, phase: "off", error: error.detail })),
      ),
    );
    live = opened;
    yield* update((state) => ({ ...state, phase: "idle" }));
    yield* armIdleClose();
  }, opening.withPermits(1));

  const ensureLive = Effect.suspend(() => {
    if (live !== null) return Effect.succeed(live);
    if (resumeWith === null) return Effect.fail(failure("off", "Drift is off."));
    return start(resumeWith).pipe(
      Effect.flatMap(() =>
        live === null ? Effect.fail(failure("off", "Drift is off.")) : Effect.succeed(live),
      ),
    );
  });

  const interrupt = Effect.fn("DriftService.interrupt")(function* (current: Live) {
    const turn = current.turn;
    if (turn === null) return;
    turn.stopped = true;
    const providerTurnId = yield* Deferred.await(turn.providerTurnId).pipe(
      Effect.timeoutOption("5 seconds"),
    );
    if (Option.isNone(providerTurnId)) {
      yield* endTurn(current, "interrupted");
      return;
    }
    yield* current.runtime
      .interruptTurn({
        providerThread: current.providerThread,
        providerTurnId: providerTurnId.value,
      })
      .pipe(Effect.ignore);
  });

  /** Stops the work and takes down what it showed. */
  const halt = (current: Live) => interrupt(current).pipe(Effect.andThen(clearScreen));

  const stop: DriftService["Service"]["stop"] = Effect.suspend(() =>
    live === null ? Effect.void : halt(live),
  );

  const message = (text: string) =>
    uuid.pipe(
      Effect.map((id) => ({
        messageId: MessageId.make(`message:drift:${id}`),
        text,
        attachments: [],
        createdBy: "user" as const,
        creationSource: "server" as const,
      })),
    );

  const startTurn = Effect.fn("DriftService.startTurn")(function* (
    current: Live,
    requestId: string,
    text: string,
  ) {
    current.runOrdinal += 1;
    const runId = IdAllocator.derive.run({
      threadId: current.appThread.id,
      ordinal: current.runOrdinal,
    });
    const attemptId = IdAllocator.derive.runAttempt({ runId, attemptOrdinal: 1 });
    const turn: Turn = {
      runId,
      attemptId,
      providerTurnId: yield* Deferred.make<ProviderTurnId>(),
      knownProviderTurnId: null,
      startedBy: requestId,
      requestIds: [requestId],
      reply: null,
      stopped: false,
    };
    current.turn = turn;
    const prompt = driftPrompt(text, !current.instructed);
    current.instructed = true;
    yield* update((state) => ({ ...state, phase: "working", error: null }));
    yield* current.runtime
      .startTurn({
        appThread: current.appThread,
        threadId: current.appThread.id,
        runId,
        runOrdinal: current.runOrdinal,
        providerTurnOrdinal: current.runOrdinal,
        attemptId,
        rootNodeId: IdAllocator.derive.rootNode({ runId }),
        providerThread: current.providerThread,
        message: yield* message(prompt),
        modelSelection: current.modelSelection,
        runtimePolicy: current.runtimePolicy,
      })
      .pipe(
        Effect.catch((cause) =>
          endTurn(current, "failed").pipe(
            Effect.andThen(
              update((state) => ({
                ...state,
                error: `Drift could not start that: ${cause.message}`,
              })),
            ),
          ),
        ),
      );
  });

  const steer = Effect.fn("DriftService.steer")(function* (
    current: Live,
    turn: Turn,
    requestId: string,
    text: string,
  ) {
    turn.requestIds.push(requestId);
    const providerTurnId = yield* Deferred.await(turn.providerTurnId).pipe(
      Effect.timeoutOption("10 seconds"),
    );
    if (
      Option.isNone(providerTurnId) ||
      !current.runtime.providerSession.capabilities.turns.supportsActiveSteering
    ) {
      // A provider that cannot take a message mid-turn stops, and the words start the next turn.
      yield* interrupt(current);
      return yield* startTurn(current, requestId, text);
    }
    yield* current.runtime
      .steerTurn({
        threadId: current.appThread.id,
        runId: turn.runId,
        providerThread: current.providerThread,
        providerTurnId: providerTurnId.value,
        message: yield* message(text),
      })
      .pipe(Effect.catch(() => startTurn(current, requestId, text)));
  });

  /** Jev hears every utterance beside the agent: a stop stops, and stray speech undoes its own turn. */
  const review = Effect.fn("DriftService.review")(function* (
    current: Live,
    requestId: string,
    text: string,
    working: boolean,
  ) {
    const key = yield* cloudSpeech.apiKey("openrouter").pipe(Effect.option);
    if (Option.isNone(key)) return;
    const route = yield* askJev(http, key.value, text, working);
    if (route === "stop") {
      yield* setRequest(requestId, { status: "stopped" });
      if (live === current) yield* halt(current);
    } else if (route === "other") {
      yield* setRequest(requestId, { status: "ignored" });
      if (live === current && current.turn?.startedBy === requestId) yield* interrupt(current);
    }
  });

  const say: DriftService["Service"]["say"] = Effect.fn("DriftService.say")(function* (text) {
    const current = yield* ensureLive;
    yield* armIdleClose();
    requestCount += 1;
    const id = `request-${requestCount}`;
    const at = DateTime.formatIso(yield* DateTime.now);
    const working = current.turn !== null;
    yield* update((state) => ({
      ...state,
      error: null,
      recent: [
        ...state.recent,
        { id, said: text, reply: null, status: "working" as const, at },
      ].slice(-RECENT_LIMIT),
    }));
    if (STOP_WORDS.test(text.trim())) {
      yield* setRequest(id, { status: "stopped" });
      return yield* halt(current);
    }
    yield* review(current, id, text, working).pipe(Effect.forkIn(current.scope));
    const turn = current.turn;
    if (turn !== null && !turn.stopped) return yield* steer(current, turn, id, text);
    return yield* startTurn(current, id, text);
  });

  const end: DriftService["Service"]["end"] = Effect.gen(function* () {
    resumeWith = null;
    lastShown = null;
    if (live !== null) yield* interrupt(live);
    yield* close();
    yield* update((state) => ({ ...state, phase: "off", error: null }));
  });

  const transcribe: DriftService["Service"]["transcribe"] = Effect.fn("DriftService.transcribe")(
    function* (input) {
      const realtime = (yield* ensureLive).realtime;
      if (realtime === null) return yield* failure("off", "Drift is not transcribing with OpenAI.");
      const bytes = Buffer.from(input.pcm16Base64, "base64");
      const samples = new Int16Array(Uint8Array.from(bytes).buffer);
      const text = yield* realtime
        .transcribe(samples)
        .pipe(Effect.mapError((error) => failure("failed", error.message)));
      // The same corrections a batch transcript gets.
      const corrected = applySpeechAliases(text, input.options.speechCustomWords);
      return (
        input.options.speechRemoveFillerWords
          ? removeSpeechFillerWords(
              corrected,
              effectiveSpeechLanguage(cloudSpeechLanguages, input.options.speechLanguage),
              input.options.speechCorrectionWord,
            )
          : corrected
      ).trim();
    },
  );

  const show: DriftService["Service"]["show"] = (content) =>
    live === null
      ? Effect.fail(failure("off", "Drift is off."))
      : content === null
        ? clearScreen
        : setScreen(content);

  yield* Effect.addFinalizer(() => close());

  return DriftService.of({
    state: SubscriptionRef.changes(stateRef),
    start,
    say,
    stop,
    end,
    transcribe,
    show,
  });
});

export const layer = Layer.effect(DriftService, make);
