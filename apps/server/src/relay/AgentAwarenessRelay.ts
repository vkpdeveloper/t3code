import { makeForegroundWorkTracker } from "../orchestration-v2/foregroundWork.ts";
import type { AgentAwarenessThread } from "../orchestration-v2/ProjectionStore.ts";
import { ThreadId, type EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  isListedThreadLineage,
  type OrchestrationV2DomainEvent,
} from "@t3tools/contracts/orchestrationV2";
import type { Project } from "@t3tools/contracts/project";
import {
  RelayApi,
  RelayAgentActivityPublishRateLimitedError,
  RelayAuthInvalidError,
  type AgentActivityFeedEvent,
  type RelayAgentActivityPublishProofPayload,
  type RelayAgentActivityState,
} from "@t3tools/contracts/relay";
import {
  type SubagentRequestAwareness,
  projectThreadAwarenessV2,
  subagentUserWait,
  turnItemCanChangeUserWait,
} from "@t3tools/shared/agentAwareness";
import { inBotQuietHours } from "@t3tools/shared/botNotifications";
import { turnItemUpdateCanEndBackgroundWork } from "@t3tools/shared/orchestrationV2PendingBackgroundWork";
import { makeDrainableWorker } from "@t3tools/shared/DrainableWorker";
import { withRelayClientTracing } from "@t3tools/shared/relayTracing";
import { normalizeRelayIssuer, RELAY_ACTIVITY_PUBLISH_TYP } from "@t3tools/shared/relayJwt";
import * as Cause from "effect/Cause";
import * as Clock from "effect/Clock";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Latch from "effect/Latch";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as PubSub from "effect/PubSub";
import * as Queue from "effect/Queue";
import * as Schema from "effect/Schema";
import type * as Scope from "effect/Scope";
import * as Semaphore from "effect/Semaphore";
import * as Stream from "effect/Stream";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";
import * as HttpApiClient from "effect/http-api/HttpApiClient";

import * as ServerSecretStore from "../auth/ServerSecretStore.ts";
import {
  type BotAwareness,
  botAwarenessState,
  botNews,
  botReplyPreview,
} from "../bots/botAwareness.ts";
import * as BotStore from "../bots/BotStore.ts";
import {
  AGENT_ACTIVITY_PENDING_REMOVALS_SECRET,
  isAgentActivityPublishingEnabledValue,
  PUBLISH_AGENT_ACTIVITY_SECRET,
  RELAY_ENVIRONMENT_CREDENTIAL_SECRET,
  RELAY_ISSUER_SECRET,
  RELAY_URL_SECRET,
} from "../cloud/config.ts";
import { EnvironmentSigningKey } from "../cloud/environmentKeys.ts";
import * as ServerEnvironment from "../environment/ServerEnvironment.ts";
import * as ThreadManagement from "../orchestration-v2/ThreadManagementService.ts";
import { isSnoozed } from "../orchestration-v2/ThreadSettlementService.ts";
import * as ProjectService from "../project/ProjectService.ts";
import { forkParked } from "../serverActivation.ts";

export class AgentAwarenessRelay extends Context.Service<
  AgentAwarenessRelay,
  {
    readonly publishThread: (threadId: ThreadId) => Effect.Effect<void>;
    readonly drain: Effect.Effect<void>;
    readonly requestCatchUp: () => Effect.Effect<void>;
    /** Call once the link's credential is gone, before another link is stored. */
    readonly forgetLink: Effect.Effect<void>;
    readonly start: () => Effect.Effect<void, never, Scope.Scope>;
    /**
     * The states this server publishes to T3 Connect, tracked only while someone subscribes,
     * linked or not. `updates` follow `states` without gaps or repeats.
     */
    readonly subscribeAgentActivity: Effect.Effect<
      {
        readonly states: ReadonlyArray<RelayAgentActivityState>;
        readonly updates: Stream.Stream<AgentActivityFeedEvent>;
      },
      never,
      Scope.Scope
    >;
  }
>()("t3/relay/AgentAwarenessRelay") {}

function eventThreadId(event: OrchestrationV2DomainEvent): ThreadId {
  return event.threadId;
}

function shouldPublishAgentAwarenessEvent(
  event: OrchestrationV2DomainEvent,
  foreground: boolean,
): boolean {
  if (event.type === "thread.created" && event.payload.historyOrigin === "v1_import") {
    return false;
  }
  switch (event.type) {
    case "thread.created":
    case "thread.archived":
    case "thread.unarchived":
    case "thread.deleted":
    case "thread.metadata-updated":
    case "thread.pull-request-link-updated":
    case "thread.pull-request-synced":
    case "thread.issue-synced":
    case "thread.settled":
    case "thread.model-selection-updated":
    case "thread.provider-switched":
    case "run.created":
    case "run.updated":
    case "runtime-request.updated":
    case "subagent.updated":
    case "provider-thread.updated":
      return true;
    // Unsettling must not re-alert a dismissed result.
    case "thread.unsettled":
    case "thread.guest-share-updated":
    case "thread.snoozed":
    case "thread.unsnoozed":
    case "thread.auto-settle-set":
    case "thread.pinned":
    case "thread.unpinned":
    case "thread.pin-reordered":
    case "thread.active-reordered":
    case "thread.tags-updated":
    case "thread.tool-overrides-updated":
    case "thread.visited":
    case "thread.visit-recorded":
    case "thread.marked-unread":
    case "thread.runtime-mode-updated":
    case "thread.interaction-mode-updated":
    case "run.background-work-cancelled":
    case "run.output-submitted":
    case "run-attempt.created":
    case "run-attempt.updated":
    case "node.updated":
    case "provider-session.attached":
    case "provider-session.updated":
    case "provider-session.detached":
    case "provider-turn.updated":
      return false;
    case "turn-item.updated":
      return (
        turnItemCanChangeUserWait(event.payload) ||
        (!foreground && turnItemUpdateCanEndBackgroundWork(event.payload))
      );
    case "message.updated":
    case "plan.updated":
    case "checkpoint-scope.created":
    case "checkpoint.captured":
    case "checkpoint.rollback-requested":
    case "context-handoff.updated":
    case "context-transfer.created":
    case "context-transfer.updated":
      return false;
  }
}

export const makeAgentAwarenessPublishWorker = Effect.fnUntraced(function* <R>(
  publish: (threadId: ThreadId) => Effect.Effect<void, never, R>,
) {
  const queued = new Set<ThreadId>();
  const worker = yield* makeDrainableWorker((threadId: ThreadId) =>
    Effect.sync(() => queued.delete(threadId)).pipe(Effect.andThen(publish(threadId))),
  );
  const enqueue = (threadId: ThreadId) =>
    Effect.suspend(() => {
      if (queued.has(threadId)) return Effect.void;
      // Remove queued IDs when processing starts so publication can queue one later update.
      queued.add(threadId);
      return worker.enqueue(threadId);
    }).pipe(Effect.uninterruptible);
  return { enqueue, drain: worker.drain };
});

function agentAwarenessPublishIdentity(
  state: RelayAgentActivityState | null,
  waitRequestId: string | null = null,
  resultId: string | null = null,
): string {
  if (state === null) {
    return "null";
  }
  const { updatedAt: _updatedAt, modelTitle, ...rest } = state;
  // The relay alerts on every result or wait it receives, and picking another model is not a new one.
  const meaningfulState = isHeartbeatPhase(state.phase) ? { ...rest, modelTitle } : rest;
  // A publish pause can hide the running phase between two results, just as
  // a next request reads the same as the last one but is a new wait.
  const id = state.phase === "completed" || state.phase === "failed" ? resultId : waitRequestId;
  return JSON.stringify(id === null ? meaningfulState : [meaningfulState, id]);
}

const CLEARED_PUBLISH_IDENTITY = agentAwarenessPublishIdentity(null);
const UNCONFIRMED_PUBLISH_IDENTITY = "unconfirmed";

// A published tombstone stays recorded so repeats are skipped, but it is not live state.
function hasLivePublishedState(
  publishedStateByThread: ReadonlyMap<ThreadId, string>,
  threadId: ThreadId,
): boolean {
  const identity = publishedStateByThread.get(threadId);
  return identity !== undefined && identity !== CLEARED_PUBLISH_IDENTITY;
}

function resolveAgentActivityPublishingStartupState(input: {
  readonly relayConfigured: boolean;
  readonly publishEnabled: boolean;
}): "waiting-for-link" | "disabled" | "enabled" {
  if (!input.relayConfigured) {
    return "waiting-for-link";
  }
  return input.publishEnabled ? "enabled" : "disabled";
}

// The relay marks a Live Activity stale 10 minutes after each push, so a long run with no phase
// change must be re-published sooner or iOS shows "Out of date".
const RELAY_AGENT_ACTIVITY_HEARTBEAT_INTERVAL_MS = 4 * 60 * 1000;

// Waiting phases are left out: Android keys alerts by phase and time, so a fresh time would re-alert.
function isHeartbeatPhase(phase: RelayAgentActivityState["phase"] | undefined): boolean {
  return phase === "starting" || phase === "running";
}

function isWaitingPhase(phase: RelayAgentActivityState["phase"] | undefined): boolean {
  return phase === "waiting_for_approval" || phase === "waiting_for_input";
}

// The same wait reads the same apart from the project and thread titles, which a rename changes.
function waitIdentity(state: RelayAgentActivityState, waitRequestId: string | null): string {
  return agentAwarenessPublishIdentity(
    { ...state, projectTitle: "", threadTitle: "" },
    waitRequestId,
  );
}

const RELAY_AGENT_ACTIVITY_DETAIL_MAX_LENGTH = 160;
const REDACTED_RELAY_AGENT_FAILURE_DETAIL = "The agent run failed.";
const RELAY_AGENT_ACTIVITY_RETRY_DELAYS_MS = [1_000, 2_000, 4_000, 8_000, 16_000] as const;
const isRelayAuthInvalidError = Schema.is(RelayAuthInvalidError);
const isRelayPublishRateLimitedError = Schema.is(RelayAgentActivityPublishRateLimitedError);
const PendingRemovalsJson = Schema.fromJsonString(Schema.Array(ThreadId));
const decodePendingRemovals = Schema.decodeUnknownOption(PendingRemovalsJson);
const encodePendingRemovals = Schema.encodeEffect(PendingRemovalsJson);
// Nothing else re-queues a thread when the network returns, so a lost terminal state is retried until it lands.
const RELAY_AGENT_ACTIVITY_STEADY_RETRY_DELAY_MS = 60_000;

function sanitizeRelayAgentActivityState(
  state: RelayAgentActivityState | null,
): RelayAgentActivityState | null {
  if (state === null) {
    return null;
  }
  const { detail: _detail, ...rest } = state;
  const detail = (state.phase === "failed" ? REDACTED_RELAY_AGENT_FAILURE_DETAIL : state.detail)
    ?.trim()
    .slice(0, RELAY_AGENT_ACTIVITY_DETAIL_MAX_LENGTH)
    .trim();
  return detail ? { ...rest, detail } : rest;
}

function relayEnvironmentClient(token: string) {
  return HttpClient.mapRequest(HttpClientRequest.setHeader("authorization", `Bearer ${token}`));
}

function deliveryStats(
  deliveries: ReadonlyArray<{
    readonly ok: boolean;
    readonly queued?: boolean | undefined;
    readonly kind: string;
    readonly apnsStatus?: number | null;
    readonly apnsReason?: string | null;
  }>,
) {
  let queued = 0;
  let successful = 0;
  let failed = 0;
  const failedReasons: string[] = [];
  const kinds = new Set<string>();

  for (const delivery of deliveries) {
    kinds.add(delivery.kind);
    if (delivery.queued) {
      queued += 1;
      continue;
    }
    if (delivery.ok) {
      successful += 1;
      continue;
    }
    failed += 1;
    failedReasons.push(`${delivery.apnsStatus ?? "transport"}:${delivery.apnsReason ?? "unknown"}`);
  }

  return {
    total: deliveries.length,
    queued,
    successful,
    failed,
    kinds: [...kinds],
    failedReasons,
  };
}

const makePublishProof = Effect.fn("makePublishProof")(function* (input: {
  readonly relayIssuer: string;
  readonly environmentId: string;
  readonly threadId: ThreadId;
  readonly state: RelayAgentActivityState | null;
  readonly jti: string;
}) {
  const now = yield* DateTime.now;
  const expiresAt = DateTime.add(now, { minutes: 5 });
  const payload = {
    iss: `t3-env:${input.environmentId}`,
    aud: normalizeRelayIssuer(input.relayIssuer),
    sub: input.environmentId,
    jti: input.jti,
    iat: Math.floor(now.epochMilliseconds / 1_000),
    exp: Math.floor(expiresAt.epochMilliseconds / 1_000),
    environmentId: input.environmentId as RelayAgentActivityPublishProofPayload["environmentId"],
    threadId: input.threadId,
    state: input.state,
  } satisfies RelayAgentActivityPublishProofPayload;
  const signingKey = yield* EnvironmentSigningKey;
  return yield* signingKey.sign({ typ: RELAY_ACTIVITY_PUBLISH_TYP, payload });
});

function describeThreadShellForAwareness(
  thread: Option.Option<AgentAwarenessThread>,
): Record<string, unknown> {
  if (Option.isNone(thread)) {
    return { found: false };
  }
  const shell = thread.value;
  return {
    found: true,
    status: shell.status,
    activityRunStatus: shell.activityRunStatus ?? null,
    activeRunId: shell.activeRunId ?? null,
    latestRunId: shell.latestRunId ?? null,
    pendingRuntimeRequestKind: shell.pendingRuntimeRequest?.kind ?? null,
    hasActionableProposedPlan: shell.hasActionableProposedPlan,
  };
}

interface WaitingChild {
  readonly topLevelThreadId: ThreadId;
}

interface SubagentWait extends SubagentRequestAwareness {
  readonly child: WaitingChild;
}

/** What one consumer was sent, so the relay and local subscribers each decide repeats and holds. */
interface AnnouncedActivity {
  readonly identities: Map<ThreadId, string>;
  // Confirm through the same worker so tombstones cannot race live updates; recovery clears the deadline.
  readonly confirmDeadlines: Map<ThreadId, number>;
  // Threads whose confirmation holds a completion, so a thread that settles during the hold still alerts.
  readonly heldCompletions: Set<ThreadId>;
  // Android keys alerts by phase and time. Keep each child's first alert time
  // even when a sibling's newer request temporarily takes over the parent row.
  readonly childAlerts: WeakMap<
    WaitingChild,
    { readonly requestId: string; readonly updatedAt: string }
  >;
  // Threads last sent as starting or running, the only ones the heartbeat renews. True once
  // the sweep owes one a re-send, and until that send succeeds, so a failed one is retried.
  readonly heartbeatDue: Map<ThreadId, boolean>;
  // A project rename emits no thread event, so the sweep re-reads waiting threads. The thread's time
  // can move without a new wait, so each open wait keeps the time it was first sent with, even if
  // the answer was lost, and Android does not re-alert.
  readonly waits: Map<ThreadId, Map<string, string>>;
}

const makeAnnouncedActivity = (): AnnouncedActivity => ({
  identities: new Map(),
  confirmDeadlines: new Map(),
  heldCompletions: new Set(),
  childAlerts: new WeakMap(),
  heartbeatDue: new Map(),
  waits: new Map(),
});

interface LocalActivityUpdate {
  readonly sequence: number;
  readonly event: AgentActivityFeedEvent;
}

interface LocalActivityFeed {
  readonly announced: AnnouncedActivity;
  readonly states: Map<ThreadId, RelayAgentActivityState>;
  readonly updates: PubSub.PubSub<LocalActivityUpdate>;
  sequence: number;
  subscribers: number;
}

const waitingUser = (thread: AgentAwarenessThread | null) =>
  thread !== null && thread.archivedAt === null ? subagentUserWait(thread) : null;

const hasSideChatResult = (environmentId: EnvironmentId, thread: AgentAwarenessThread) =>
  thread.lineage.sideChat === true &&
  thread.archivedAt === null &&
  projectThreadAwarenessV2({ environmentId, project: { title: "" }, thread }) !== null;

function resolveAgentAwarenessRelayPublishSnapshot(input: {
  readonly environmentId: EnvironmentId;
  readonly thread: Option.Option<AgentAwarenessThread>;
  readonly project: Option.Option<Project>;
  readonly pendingSubagentRequest: SubagentWait | null;
  readonly bot?: BotAwareness | null;
}): {
  readonly projectId: string | null;
  readonly state: RelayAgentActivityState | null;
  /** The child request behind the state's wait, when the parent isn't waiting itself. */
  readonly subagentWait: SubagentWait | null;
  /** The request the state waits on, the thread's own or its child's. */
  readonly waitRequestId: string | null;
  readonly reason: "snapshot" | "thread-not-found" | "project-not-found";
} {
  if (Option.isNone(input.thread)) {
    return {
      projectId: null,
      state: null,
      subagentWait: null,
      waitRequestId: null,
      reason: "thread-not-found",
    };
  }
  if (Option.isNone(input.project)) {
    return {
      projectId: input.thread.value.projectId,
      state: null,
      subagentWait: null,
      waitRequestId: null,
      reason: "project-not-found",
    };
  }
  const { value: thread } = input.thread;
  const awarenessInput = {
    environmentId: input.environmentId,
    project: input.project.value,
    // A bot's news stands beside its latest run, which may have said nothing or been stopped.
    thread:
      input.bot?.news != null && thread.activeRunId === null && thread.activityRunStatus == null
        ? {
            ...thread,
            status: "completed" as const,
            latestRunStopRequested: false,
            latestRunQuiet: false,
            settledOverride: null,
          }
        : thread,
  };
  const state = projectThreadAwarenessV2({
    ...awarenessInput,
    pendingSubagentRequest: input.pendingSubagentRequest,
  });
  const childDrivesWait =
    input.pendingSubagentRequest !== null &&
    state?.phase !== projectThreadAwarenessV2(awarenessInput)?.phase;
  const ownRequest = input.thread.value.pendingRuntimeRequest;
  const subagentWait = childDrivesWait ? input.pendingSubagentRequest : null;
  const shown = snoozedCompletion(input.thread.value, state)
    ? null
    : sanitizeRelayAgentActivityState(state);
  return {
    projectId: input.thread.value.projectId,
    state: input.bot == null ? shown : botAwarenessState(shown, input.bot),
    subagentWait,
    waitRequestId:
      subagentWait?.requestId ??
      (ownRequest !== null && ownRequest.kind !== "auth_refresh" ? ownRequest.id : null),
    reason: "snapshot",
  };
}

interface AgentActivityAnnouncement {
  readonly projectId: string | null;
  readonly state: RelayAgentActivityState | null;
  readonly reason: string;
  readonly heartbeatDue: boolean;
}

interface AgentActivityPass {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly threadShell: AgentAwarenessThread | null;
  readonly thread: Option.Option<AgentAwarenessThread>;
  readonly project: Option.Option<Project>;
  readonly bot: BotAwareness | null;
  readonly snapshot: ReturnType<typeof resolveAgentAwarenessRelayPublishSnapshot>;
}

// Checked at completion time, so a completion processed after the wake stays silent too.
function snoozedCompletion(
  thread: AgentAwarenessThread,
  state: { readonly phase: string } | null,
): boolean {
  if (state?.phase !== "completed" || thread.latestRunCompletedAt == null) return false;
  const completedAt = DateTime.toEpochMillis(thread.latestRunCompletedAt);
  if (thread.snoozedAt != null && completedAt < DateTime.toEpochMillis(thread.snoozedAt)) {
    return false;
  }
  return isSnoozed(thread, completedAt);
}

function terminalWorkSinceStart(thread: AgentAwarenessThread, startedAt: number): boolean {
  return (
    thread.latestRunCompletedAt != null &&
    DateTime.toEpochMillis(thread.latestRunCompletedAt) > startedAt
  );
}

export function resolveAgentAwarenessRelayActiveThreadIds(input: {
  readonly environmentId: EnvironmentId;
  readonly startedAt: number;
  readonly projects: ReadonlyArray<Pick<Project, "id" | "title">>;
  readonly threads: ReadonlyArray<AgentAwarenessThread>;
}): ReadonlyArray<ThreadId> {
  const projectById = new Map(input.projects.map((project) => [project.id, project]));
  return input.threads
    .filter((thread) => {
      // Publishing a waiting subagent republishes its top-level thread.
      if (subagentUserWait(thread) !== null) return true;
      const project = projectById.get(thread.projectId);
      if (!project) {
        return false;
      }
      const state = projectThreadAwarenessV2({
        environmentId: input.environmentId,
        project,
        thread,
      });
      return (
        state !== null &&
        (state.phase !== "completed" && state.phase !== "failed"
          ? true
          : terminalWorkSinceStart(thread, input.startedAt))
      );
    })
    .map((thread) => thread.id);
}

export interface AgentAwarenessSource {
  readonly threads: Pick<
    ThreadManagement.ThreadManagementService["Service"],
    "getAgentAwarenessSnapshot" | "getThreadRecords" | "streamReactorEvents"
  >;
  readonly projects: Pick<ProjectService.ProjectService["Service"], "getById" | "snapshot">;
}

/** @public */
export const makeWithSource = Effect.fn("AgentAwarenessRelay.makeWithSource")(function* ({
  threads,
  projects,
}: AgentAwarenessSource) {
  const secrets = yield* ServerSecretStore.ServerSecretStore;
  const serverEnvironment = yield* ServerEnvironment.ServerEnvironmentIdentity;
  const random = yield* SecureRandom.SecureRandom;
  const signingKey = yield* EnvironmentSigningKey;
  const scope = yield* Effect.scope;
  const startedAt = (yield* DateTime.now).epochMilliseconds;
  const catchUpRequests = yield* Queue.dropping<void>(1);
  const catchUpIdle = yield* Latch.make(true);
  const relayAnnounced = makeAnnouncedActivity();
  // Exists only while a client subscribes, so an unwatched, unlinked server tracks nothing.
  let localFeed: LocalActivityFeed | undefined;
  const subagentRequests = new Map<ThreadId, WaitingChild>();
  // Removals and terminal updates the relay has not confirmed. Persisted because a restart loses
  // the hold and retry timers, and nothing else re-sends them; the relay would show a live row
  // as running until its TTL.
  const pendingRemovals = new Set<ThreadId>(
    yield* secrets.get(AGENT_ACTIVITY_PENDING_REMOVALS_SECRET).pipe(
      Effect.map((bytes) =>
        Option.isSome(bytes)
          ? Option.getOrElse(decodePendingRemovals(new TextDecoder().decode(bytes.value)), () => [])
          : [],
      ),
      Effect.orElseSucceed((): ReadonlyArray<ThreadId> => []),
    ),
  );
  const savePendingRemovals = Effect.suspend(() =>
    encodePendingRemovals([...pendingRemovals]),
  ).pipe(
    Effect.flatMap((json) =>
      secrets.set(AGENT_ACTIVITY_PENDING_REMOVALS_SECRET, new TextEncoder().encode(json)),
    ),
    Effect.catch((error) =>
      Effect.logWarning("failed to save pending agent activity removals", { error }),
    ),
  );
  const setPendingRemoval = (threadId: ThreadId, pending: boolean) =>
    Effect.suspend(() => {
      if (pendingRemovals.has(threadId) === pending) return Effect.void;
      if (pending) pendingRemovals.add(threadId);
      else pendingRemovals.delete(threadId);
      return savePendingRemovals;
    });
  // Optional so harnesses without bots publish every thread as before.
  const bots = yield* Effect.serviceOption(BotStore.BotStore);

  const readSecretString = (name: string) =>
    secrets
      .get(name)
      .pipe(
        Effect.map((bytes) =>
          Option.isSome(bytes) ? new TextDecoder().decode(bytes.value) : null,
        ),
      );

  const readRelayConfig = Effect.gen(function* () {
    const [url, issuer, environmentCredential] = yield* Effect.all(
      [
        readSecretString(RELAY_URL_SECRET),
        readSecretString(RELAY_ISSUER_SECRET),
        readSecretString(RELAY_ENVIRONMENT_CREDENTIAL_SECRET),
      ],
      { concurrency: "unbounded" },
    );
    return url && environmentCredential
      ? { url, issuer: issuer ?? url, environmentCredential }
      : null;
  });

  const readPublishAgentActivityEnabled = readSecretString(PUBLISH_AGENT_ACTIVITY_SECRET).pipe(
    Effect.map(isAgentActivityPublishingEnabledValue),
  );

  const makeRelayClient = (relayConfig: {
    readonly url: string;
    readonly environmentCredential: string;
  }) =>
    HttpApiClient.make(RelayApi, {
      baseUrl: relayConfig.url,
      transformClient: relayEnvironmentClient(relayConfig.environmentCredential),
    });

  let cachedRelayClient: Effect.Success<ReturnType<typeof makeRelayClient>> | undefined;
  let publishedRelayConfig: NonNullable<Effect.Success<typeof readRelayConfig>> | undefined;

  let schedulePublishConfirm: (threadId: ThreadId) => Effect.Effect<void> = () => Effect.void;
  // Bumped when the link is forgotten, so nothing armed or in flight under it reaches the next.
  let linkGeneration = 0;
  const publishRetries = new Map<
    ThreadId,
    { readonly attempts: number; timer: Fiber.Fiber<void> | undefined }
  >();
  const cancelPublishRetry = Effect.fnUntraced(function* (threadId: ThreadId) {
    const retry = publishRetries.get(threadId);
    publishRetries.delete(threadId);
    if (retry?.timer !== undefined) yield* Fiber.interrupt(retry.timer);
  });
  const cancelPublishRetries = Effect.suspend(() =>
    Effect.forEach([...publishRetries.keys()], cancelPublishRetry, { discard: true }),
  );
  let schedulePublishRetry: (threadId: ThreadId) => Effect.Effect<void> = () => Effect.void;
  // A not_authorized rejection is permanent for this credential; relinking stores a new one.
  let rejectedEnvironmentCredential: string | undefined;
  let enqueueTopLevelPublish: (threadId: ThreadId) => Effect.Effect<void> = () => Effect.void;
  // The relay limits publishes per environment, so a 429 pauses every thread. Threads that change
  // during the pause publish their latest state once when it ends.
  let publishPausedUntilMs = 0;
  const pausedThreads = new Set<ThreadId>();
  const pausePublishing = Effect.fnUntraced(function* (
    threadId: ThreadId,
    retryAfterSeconds: number,
  ) {
    pausedThreads.add(threadId);
    yield* cancelPublishRetry(threadId);
    const now = yield* Clock.currentTimeMillis;
    if (now < publishPausedUntilMs) return;
    publishPausedUntilMs = now + retryAfterSeconds * 1_000;
    yield* Effect.logWarning("T3 Connect is rate limiting agent activity; pausing publishes", {
      retryAfterSeconds,
    });
    yield* Effect.sleep(retryAfterSeconds * 1_000).pipe(
      Effect.andThen(
        Effect.suspend(() => {
          const threads = [...pausedThreads];
          pausedThreads.clear();
          return Effect.forEach(threads, (id) => enqueueTopLevelPublish(id), { discard: true });
        }),
      ),
      Effect.forkIn(scope),
    );
  });
  const resetPublishedConnection = Effect.sync(() => {
    publishedRelayConfig = undefined;
    cachedRelayClient = undefined;
    relayAnnounced.identities.clear();
    relayAnnounced.confirmDeadlines.clear();
    relayAnnounced.heldCompletions.clear();
    relayAnnounced.heartbeatDue.clear();
    relayAnnounced.waits.clear();
  });

  // Everything published or owed belongs to the link, so the next link must not replay it. This
  // never waits on a publish: unlink has to answer within the CLI's deadline. The rate limit is
  // the environment's, so its deadline stays.
  const forgetLink = Effect.suspend(() => {
    linkGeneration += 1;
    pendingRemovals.clear();
    pausedThreads.clear();
    return Effect.all(
      [
        cancelPublishRetries,
        resetPublishedConnection,
        secrets
          .remove(AGENT_ACTIVITY_PENDING_REMOVALS_SECRET)
          .pipe(
            Effect.catch((error) =>
              Effect.logWarning("failed to clear pending agent activity removals", { error }),
            ),
          ),
      ],
      { discard: true },
    );
  }).pipe(Effect.uninterruptible, Effect.withSpan("AgentAwarenessRelay.forgetLink"));

  // Null when this pass must skip the relay, after forgetting what an earlier link was sent.
  const readPublishingRelayConfig = Effect.fnUntraced(function* (threadId: ThreadId) {
    const publishAgentActivity = yield* readPublishAgentActivityEnabled;
    if (!publishAgentActivity) {
      yield* cancelPublishRetries;
      yield* resetPublishedConnection;
      yield* Effect.logDebug("agent activity publish skipped; publication disabled", {
        threadId,
      });
      return null;
    }
    const relayConfig = yield* readRelayConfig;
    if (!relayConfig) {
      yield* cancelPublishRetries;
      yield* resetPublishedConnection;
      yield* Effect.logDebug("agent activity publish skipped; relay link credentials unavailable", {
        threadId,
      });
      return null;
    }
    if (relayConfig.environmentCredential === rejectedEnvironmentCredential) {
      yield* cancelPublishRetries;
      yield* Effect.logDebug("agent activity publish skipped; relay rejected this link", {
        threadId,
      });
      return null;
    }
    if (
      publishedRelayConfig?.url !== relayConfig.url ||
      publishedRelayConfig.issuer !== relayConfig.issuer ||
      publishedRelayConfig.environmentCredential !== relayConfig.environmentCredential
    ) {
      yield* resetPublishedConnection;
      publishedRelayConfig = relayConfig;
    }
    return relayConfig;
  });

  const publishToRelay = Effect.fn("relay.agent_activity.publish")(function* (
    relayConfig: NonNullable<Effect.Success<typeof readRelayConfig>>,
    environmentId: EnvironmentId,
    threadId: ThreadId,
    input: AgentActivityAnnouncement,
  ) {
    if (cachedRelayClient === undefined) {
      cachedRelayClient = yield* makeRelayClient(relayConfig);
    }
    const relayClient = cachedRelayClient;
    const proof = yield* makePublishProof({
      relayIssuer: relayConfig.issuer,
      environmentId,
      threadId,
      state: input.state,
      jti: yield* random.uuidV4(),
    }).pipe(Effect.provideService(EnvironmentSigningKey, signingKey));

    yield* Effect.logInfo("publishing agent activity for thread", {
      environmentId,
      threadId,
      projectId: input.projectId,
      statePhase: input.state?.phase ?? null,
      hasState: input.state !== null,
      reason: input.reason,
    });

    const response = yield* relayClient.server
      .publishAgentActivity({
        params: {
          environmentId,
          threadId,
        },
        payload: {
          state: input.state,
          proof,
        },
      })
      .pipe(
        Effect.timeout("10 seconds"),
        Effect.tapErrorTag("TimeoutError", () =>
          Effect.sync(() => {
            // The relay may have stored this update, so going back to work or ending has to be
            // published again.
            if (
              input.heartbeatDue ||
              (hasLivePublishedState(relayAnnounced.identities, threadId) &&
                !relayAnnounced.heartbeatDue.has(threadId))
            ) {
              return;
            }
            relayAnnounced.identities.set(threadId, UNCONFIRMED_PUBLISH_IDENTITY);
          }),
        ),
      );

    yield* Effect.logInfo("agent activity publish completed", {
      environmentId,
      threadId,
      ok: response.ok,
      deliveries: deliveryStats(response.deliveries),
    });
  });

  const publishLocally = (
    feed: LocalActivityFeed,
    threadId: ThreadId,
    state: RelayAgentActivityState | null,
  ) =>
    Effect.suspend(() => {
      if (state !== null) {
        feed.states.set(threadId, state);
      } else if (!feed.states.delete(threadId)) {
        // Subscribers never had this thread, so there is nothing to clear.
        return Effect.void;
      }
      feed.sequence += 1;
      return PubSub.publish(feed.updates, {
        sequence: feed.sequence,
        event: { _tag: "updated", threadId, state },
      }).pipe(Effect.asVoid);
    });

  // The relay's rules for what to send and when; each consumer keeps its own `announced`.
  const announceThread = Effect.fnUntraced(function* <E, R>(
    pass: AgentActivityPass,
    announced: AnnouncedActivity,
    feed: "relay" | "local",
    publish: (input: AgentActivityAnnouncement) => Effect.Effect<void, E, R>,
  ) {
    const { environmentId, threadId, threadShell, thread, project, bot, snapshot } = pass;
    const relayFeed = feed === "relay";
    const mayHoldRow =
      hasLivePublishedState(announced.identities, threadId) ||
      (relayFeed && pendingRemovals.has(threadId));
    const endedAt = Option.isSome(thread) ? thread.value.latestRunCompletedAt : null;
    const laterNewsAt =
      bot?.news != null &&
      Date.parse(bot.news.at) > (endedAt == null ? 0 : DateTime.toEpochMillis(endedAt))
        ? bot.news.at
        : null;
    // News after the run can read the same as the news before it and is still another alert.
    const resultId = laterNewsAt ?? threadShell?.latestRunId ?? null;
    const publishIdentity = agentAwarenessPublishIdentity(
      snapshot.state,
      snapshot.waitRequestId,
      resultId,
    );
    if (
      (snapshot.state?.phase === "completed" || snapshot.state?.phase === "failed") &&
      !mayHoldRow
    ) {
      const newsSinceStart = bot?.news != null && Date.parse(bot.news.at) > startedAt;
      if (
        Option.isNone(thread) ||
        !(newsSinceStart || terminalWorkSinceStart(thread.value, startedAt))
      ) {
        announced.waits.delete(threadId);
        return;
      }
    }
    const heartbeatDue =
      announced.heartbeatDue.get(threadId) === true &&
      isHeartbeatPhase(snapshot.state?.phase) &&
      announced.identities.get(threadId) === publishIdentity;
    if (
      announced.identities.get(threadId) === publishIdentity &&
      !heartbeatDue &&
      // After an earlier clear, a held completion still has to alert and a result the relay may
      // hold still has to clear.
      !(
        snapshot.state === null &&
        (announced.heldCompletions.has(threadId) || (relayFeed && pendingRemovals.has(threadId)))
      )
    ) {
      // Clear moot deadlines so later transient nulls cannot skip their deferral window.
      announced.confirmDeadlines.delete(threadId);
      announced.heldCompletions.delete(threadId);
      if (!isWaitingPhase(snapshot.state?.phase)) announced.waits.delete(threadId);
      if (relayFeed) yield* setPendingRemoval(threadId, false);
      yield* Effect.logDebug("agent activity publish skipped; projected state unchanged", {
        environmentId,
        threadId,
        feed,
        reason: snapshot.reason,
      });
      return;
    }

    // Confirm tombstones over live state to avoid removing active cards.
    // Confirm completion: a run can end moments before its continuation starts, and the relay
    // alerts on every move into completed.
    const isTerminalOrRemoved =
      snapshot.state === null ||
      snapshot.state.phase === "completed" ||
      snapshot.state.phase === "failed";
    // A running side chat publishes nothing, so its old result clears at once: a consumer alerts
    // only on a move into a result, and a quick next run would otherwise stay silent.
    const sideChatResumed =
      Option.isSome(thread) &&
      thread.value.lineage.sideChat === true &&
      thread.value.activeRunId !== null;
    const requiresConfirmation =
      snapshot.state === null ? !sideChatResumed : snapshot.state.phase === "completed";
    if (relayFeed && isTerminalOrRemoved && mayHoldRow) yield* setPendingRemoval(threadId, true);
    if (requiresConfirmation) {
      if (snapshot.state?.phase === "completed") announced.heldCompletions.add(threadId);
      const nowMs = (yield* DateTime.now).epochMilliseconds;
      const deadline = announced.confirmDeadlines.get(threadId);
      if (deadline === undefined) {
        announced.confirmDeadlines.set(threadId, nowMs + 5_000);
        yield* Effect.logInfo("agent activity publish deferred pending confirmation", {
          environmentId,
          threadId,
          feed,
          reason: snapshot.reason,
          statePhase: snapshot.state?.phase ?? null,
          shell: describeThreadShellForAwareness(thread),
        });
        yield* schedulePublishConfirm(threadId);
        return;
      }
      if (nowMs < deadline) {
        return;
      }
      yield* Effect.logInfo("agent activity deferred publish confirmed", {
        environmentId,
        threadId,
        feed,
        reason: snapshot.reason,
        statePhase: snapshot.state?.phase ?? null,
        shell: describeThreadShellForAwareness(thread),
      });
      // Settled during the hold, not resumed: alert the current completion, then clear the card
      // on a new window. Only settlement may hide it; queued or silent runs also project to null.
      const unsettled =
        snapshot.state === null &&
        announced.heldCompletions.has(threadId) &&
        Option.isSome(thread) &&
        thread.value.settledOverride === "settled"
          ? resolveAgentAwarenessRelayPublishSnapshot({
              environmentId,
              thread: Option.some({ ...thread.value, settledOverride: null }),
              project,
              pendingSubagentRequest: null,
              bot,
            })
          : null;
      if (unsettled?.state?.phase === "completed") {
        const completion = unsettled.state;
        if (relayFeed) yield* setPendingRemoval(threadId, true);
        yield* publish({
          projectId: unsettled.projectId,
          state: completion,
          reason: unsettled.reason,
          heartbeatDue,
        });
        announced.heldCompletions.delete(threadId);
        announced.heartbeatDue.delete(threadId);
        announced.waits.delete(threadId);
        announced.confirmDeadlines.set(threadId, nowMs + 5_000);
        announced.identities.set(
          threadId,
          agentAwarenessPublishIdentity(completion, null, resultId),
        );
        yield* schedulePublishConfirm(threadId);
        return;
      }
    } else {
      announced.confirmDeadlines.delete(threadId);
      announced.heldCompletions.delete(threadId);
    }

    if (snapshot.reason === "thread-not-found") {
      yield* Effect.logDebug("publishing agent activity tombstone; thread not found", {
        environmentId,
        threadId,
        feed,
      });
    } else if (snapshot.reason === "project-not-found") {
      yield* Effect.logDebug("publishing agent activity tombstone; project not found", {
        environmentId,
        threadId,
        feed,
        projectId: snapshot.projectId,
      });
    }

    const childWait = snapshot.subagentWait;
    const childAlert = childWait === null ? undefined : announced.childAlerts.get(childWait.child);
    const waitKey =
      snapshot.state !== null && isWaitingPhase(snapshot.state.phase)
        ? waitIdentity(snapshot.state, snapshot.waitRequestId)
        : null;
    const waits = announced.waits.get(threadId) ?? new Map<string, string>();
    const waitTime = waitKey === null ? undefined : waits.get(waitKey);
    const projectedState =
      snapshot.state !== null &&
      childAlert !== undefined &&
      childAlert.requestId === childWait?.requestId
        ? { ...snapshot.state, updatedAt: childAlert.updatedAt }
        : snapshot.state !== null && waitTime !== undefined
          ? { ...snapshot.state, updatedAt: waitTime }
          : snapshot.state;
    // A fresh time makes the relay push again, which renews the activity's stale date.
    const state =
      heartbeatDue && projectedState !== null
        ? { ...projectedState, updatedAt: DateTime.formatIso(yield* DateTime.now) }
        : projectedState;
    if (state !== null && waitKey !== null) {
      announced.waits.set(threadId, waits.set(waitKey, state.updatedAt));
    } else {
      announced.waits.delete(threadId);
    }
    // The relay may keep a result even if its answer is lost, so the next run still clears it.
    if (relayFeed && isTerminalOrRemoved && state !== null) {
      yield* setPendingRemoval(threadId, true);
    }
    // Phones alert on a move into a result, and later news may find the last run's still there.
    if (laterNewsAt !== null && state !== null && isTerminalOrRemoved) {
      yield* publish({
        projectId: snapshot.projectId,
        state: null,
        reason: snapshot.reason,
        heartbeatDue,
      });
    }
    yield* publish({
      projectId: snapshot.projectId,
      state,
      reason: snapshot.reason,
      heartbeatDue,
    });
    if (state !== null && childWait !== null) {
      announced.childAlerts.set(childWait.child, {
        requestId: childWait.requestId,
        updatedAt: state.updatedAt,
      });
    }
    announced.confirmDeadlines.delete(threadId);
    announced.heldCompletions.delete(threadId);
    if (isHeartbeatPhase(state?.phase)) {
      announced.heartbeatDue.set(threadId, false);
    } else {
      announced.heartbeatDue.delete(threadId);
    }
    announced.identities.set(threadId, publishIdentity);
    if (relayFeed) yield* setPendingRemoval(threadId, false);
  });

  const publishThreadUnsafe = Effect.fn("publishThreadUnsafe")(function* (threadId: ThreadId) {
    const local = localFeed;
    let relayConfig = yield* readPublishingRelayConfig(threadId);
    // A rate limit pauses only relay publishes; local subscribers keep receiving updates.
    if (relayConfig !== null && (yield* Clock.currentTimeMillis) < publishPausedUntilMs) {
      pausedThreads.add(threadId);
      relayConfig = null;
    }
    if (relayConfig === null && local === undefined) return;
    const environmentId = yield* serverEnvironment.getEnvironmentId;

    // Read only this thread; full shell reads would make each activity event scale with all threads.
    const threadShell = yield* readAwarenessThread(threadId);
    yield* trackSubagentRequest(threadId, threadShell);
    const sideChatResult = threadShell !== null && hasSideChatResult(environmentId, threadShell);
    // Subagents and unfinished side chats have no relay rows to clear; per-event tombstones would needlessly redeliver user aggregates.
    const announces = (announced: AnnouncedActivity, owesRemoval: boolean) => {
      if (
        threadShell === null ||
        isListedThreadLineage(threadShell.lineage) ||
        owesRemoval ||
        hasLivePublishedState(announced.identities, threadId) ||
        (announced.heldCompletions.has(threadId) && threadShell.activeRunId === null) ||
        sideChatResult
      ) {
        return true;
      }
      // A side chat that resumes during the hold drops the result this consumer never saw.
      announced.confirmDeadlines.delete(threadId);
      announced.heldCompletions.delete(threadId);
      return false;
    };
    const toLocal = local !== undefined && announces(local.announced, false) ? local : undefined;
    const toRelay =
      relayConfig !== null && announces(relayAnnounced, pendingRemovals.has(threadId))
        ? relayConfig
        : null;
    if (toLocal === undefined && toRelay === null) return;

    const thread =
      threadShell === null || threadShell.archivedAt !== null
        ? Option.none<AgentAwarenessThread>()
        : Option.some(threadShell);
    const project = Option.isSome(thread)
      ? yield* projects.getById(thread.value.projectId)
      : Option.none<Project>();
    const bot = Option.isSome(thread) ? yield* readBotAwareness(thread.value) : null;
    const pass: AgentActivityPass = {
      environmentId,
      threadId,
      threadShell,
      thread,
      project,
      bot,
      snapshot: resolveAgentAwarenessRelayPublishSnapshot({
        environmentId,
        thread,
        project,
        pendingSubagentRequest: yield* currentSubagentRequestFor(threadId),
        bot,
      }),
    };
    // Local first: a failed relay request retries the pass, and must not hold back subscribers.
    if (toLocal !== undefined) {
      yield* announceThread(pass, toLocal.announced, "local", (input) =>
        publishLocally(toLocal, threadId, input.state),
      );
    }
    if (toRelay !== null) {
      yield* announceThread(pass, relayAnnounced, "relay", (input) =>
        publishToRelay(toRelay, environmentId, threadId, input).pipe(withRelayClientTracing),
      );
    }
  });

  // Untraced: it runs inside publishThreadUnsafe's span. The reply is read only for a finished
  // run that alerts with it: the user's own, or an unattended one that replied.
  const readBotAwareness = Effect.fnUntraced(function* (thread: AgentAwarenessThread) {
    if (Option.isNone(bots)) return null;
    const bot = yield* bots.value.findByThreadId(thread.id).pipe(Effect.orElseSucceed(() => null));
    if (bot === null) return null;
    const runId = thread.latestRunId;
    const unattended =
      runId == null ? undefined : bot.recentRuns.find((run) => run.runId === runId);
    const reply =
      runId != null &&
      !bot.muted &&
      (unattended === undefined ||
        unattended.outcome === "running" ||
        unattended.outcome === "replied") &&
      (thread.activityRunStatus ?? thread.status) === "completed"
        ? yield* threads
            .getThreadRecords(thread.id, ["messages"], {
              messageRoles: ["assistant"],
              messageRunIds: [runId],
            })
            .pipe(
              Effect.map((records) => botReplyPreview(records.messages.at(-1)?.text ?? "")),
              Effect.orElseSucceed(() => null),
            )
        : null;
    const endedAt = thread.latestRunCompletedAt;
    return {
      name: bot.name,
      muted: bot.muted,
      quiet: endedAt != null && inBotQuietHours(bot.quietHours, DateTime.toEpochMillis(endedAt)),
      unattended,
      news: botNews(bot, thread),
      reply,
    } satisfies BotAwareness;
  });

  const readAwarenessThread = (threadId: ThreadId) =>
    threads
      .getAgentAwarenessSnapshot(threadId)
      .pipe(Effect.map((snapshot) => snapshot.threads[0] ?? null));

  // The subagent helpers below are untraced: they run per event inside
  // publishThreadUnsafe, whose span already covers them.
  const findTopLevelThreadId = Effect.fnUntraced(function* (child: AgentAwarenessThread) {
    const seen = new Set<ThreadId>([child.id]);
    let current: AgentAwarenessThread | null = child;
    while (
      current?.lineage.relationshipToParent === "subagent" ||
      current?.lineage.sideChat === true
    ) {
      const parentId: ThreadId | null = current.lineage.parentThreadId;
      if (parentId === null || seen.has(parentId)) return null;
      seen.add(parentId);
      current = yield* readAwarenessThread(parentId);
    }
    return current?.id ?? null;
  });

  const trackSubagentRequest = Effect.fnUntraced(function* (
    threadId: ThreadId,
    threadShell: AgentAwarenessThread | null,
  ) {
    const requestId = waitingUser(threadShell)?.id;
    const previous = subagentRequests.get(threadId);
    // An unchanged wait still republishes its parent: a relink catch-up reaches it only here.
    if (threadShell === null || requestId === undefined) {
      if (previous === undefined) return;
      subagentRequests.delete(threadId);
      yield* enqueueTopLevelPublish(previous.topLevelThreadId);
      return;
    }
    const topLevelThreadId =
      previous?.topLevelThreadId ?? (yield* findTopLevelThreadId(threadShell));
    if (topLevelThreadId === null) return;
    if (previous === undefined) subagentRequests.set(threadId, { topLevelThreadId });
    yield* enqueueTopLevelPublish(topLevelThreadId);
  });

  // The map can miss a child's update while publishing is off or the relay is
  // unlinked, so each waiting child is re-read before its parent is published.
  const currentSubagentRequestFor = Effect.fnUntraced(function* (topLevelThreadId: ThreadId) {
    let pending: SubagentWait | null = null;
    for (const [childId, entry] of subagentRequests) {
      if (entry.topLevelThreadId !== topLevelThreadId) continue;
      const child = yield* readAwarenessThread(childId);
      const wait = waitingUser(child);
      if (child === null || wait === null) {
        subagentRequests.delete(childId);
        continue;
      }
      // The newest wait is the one to announce.
      if (pending === null || DateTime.isGreaterThan(child.updatedAt, pending.updatedAt)) {
        pending = {
          child: entry,
          requestId: wait.id,
          updatedAt: child.updatedAt,
          waitsForInput: wait.waitsForInput,
        };
      }
    }
    return pending;
  });

  const processThreadPublish = Effect.fnUntraced(function* (threadId: ThreadId) {
    const generation = linkGeneration;
    const retry = publishRetries.get(threadId);
    if (retry?.timer !== undefined) {
      const timer = retry.timer;
      retry.timer = undefined;
      yield* Fiber.interrupt(timer);
    }
    yield* publishThreadUnsafe(threadId).pipe(
      Effect.tap(() => cancelPublishRetry(threadId)),
      Effect.catchCause((cause) => {
        if (Cause.hasInterruptsOnly(cause) || generation !== linkGeneration) return Effect.void;
        const error = Cause.findErrorOption(cause);
        const rejectedCredential = publishedRelayConfig?.environmentCredential;
        if (
          rejectedCredential !== undefined &&
          Option.isSome(error) &&
          isRelayAuthInvalidError(error.value) &&
          error.value.reason === "not_authorized"
        ) {
          rejectedEnvironmentCredential = rejectedCredential;
          return Effect.logWarning(
            "T3 Connect rejected this environment's link; agent activity publishing stops until it is linked again",
          ).pipe(Effect.andThen(cancelPublishRetries));
        }
        if (Option.isSome(error) && isRelayPublishRateLimitedError(error.value)) {
          return pausePublishing(threadId, error.value.retryAfterSeconds);
        }
        return Effect.logWarning("agent activity publish failed", {
          threadId,
          cause: Cause.pretty(cause),
        }).pipe(Effect.andThen(schedulePublishRetry(threadId)));
      }),
      Effect.withSpan("AgentAwarenessRelay.publishThread"),
    );
    // The link was forgotten while this publish ran, so what it recorded belongs to no link.
    if (generation !== linkGeneration) yield* forgetLink;
  });

  const worker = yield* makeAgentAwarenessPublishWorker(processThreadPublish);
  const enqueueThreadPublish = (threadId: ThreadId) =>
    cancelPublishRetry(threadId).pipe(Effect.andThen(worker.enqueue(threadId)));
  enqueueTopLevelPublish = enqueueThreadPublish;
  const publishThread: AgentAwarenessRelay["Service"]["publishThread"] = (threadId) =>
    enqueueThreadPublish(threadId).pipe(Effect.andThen(worker.drain));

  schedulePublishRetry = Effect.fnUntraced(function* (threadId: ThreadId) {
    const attempts = publishRetries.get(threadId)?.attempts ?? 0;
    const delayMs =
      RELAY_AGENT_ACTIVITY_RETRY_DELAYS_MS[attempts] ?? RELAY_AGENT_ACTIVITY_STEADY_RETRY_DELAY_MS;
    if (attempts === RELAY_AGENT_ACTIVITY_RETRY_DELAYS_MS.length) {
      yield* Effect.logWarning(
        "agent activity publish retry budget exhausted; retrying every minute",
        {
          threadId,
        },
      );
    }
    const retry = {
      attempts: attempts + 1,
      timer: undefined as Fiber.Fiber<void> | undefined,
    };
    publishRetries.set(threadId, retry);
    const timer = yield* Effect.sleep(delayMs).pipe(
      Effect.andThen(
        Effect.suspend(() => {
          if (publishRetries.get(threadId) !== retry) return Effect.void;
          retry.timer = undefined;
          return worker.enqueue(threadId);
        }),
      ),
      Effect.forkIn(scope),
    );
    if (publishRetries.get(threadId) !== retry) {
      yield* Fiber.interrupt(timer);
    } else {
      retry.timer = timer;
    }
  });

  const readActiveThreadIds = Effect.gen(function* () {
    const environmentId = yield* serverEnvironment.getEnvironmentId;
    const projectSnapshot = yield* projects.snapshot;
    const activitySnapshot = yield* threads.getAgentAwarenessSnapshot(undefined, {
      completedAfter: DateTime.formatIso(DateTime.makeUnsafe(startedAt)),
    });
    return resolveAgentAwarenessRelayActiveThreadIds({
      environmentId,
      startedAt,
      projects: projectSnapshot.projects,
      threads: activitySnapshot.threads,
    });
  });

  const publishActiveThreadsUnsafe = Effect.gen(function* () {
    const relayUrl = yield* readSecretString(RELAY_URL_SECRET).pipe(
      Effect.orElseSucceed(() => null),
    );
    if (!relayUrl) {
      yield* Effect.logDebug("agent activity snapshot skipped; relay link credentials unavailable");
      return "unlinked" as const;
    }
    const publishAgentActivity = yield* readPublishAgentActivityEnabled.pipe(
      Effect.orElseSucceed(() => false),
    );
    if (!publishAgentActivity) {
      yield* Effect.logDebug("agent activity snapshot skipped; publication disabled");
      return "disabled" as const;
    }
    const relayConfig = yield* readRelayConfig.pipe(Effect.orElseSucceed(() => null));
    if (!relayConfig) {
      yield* Effect.logDebug("agent activity snapshot skipped; relay link credentials unavailable");
      return "unlinked" as const;
    }
    const activeThreadIds = new Set([...(yield* readActiveThreadIds), ...pendingRemovals]);
    if (activeThreadIds.size === 0) {
      yield* Effect.logDebug("agent activity snapshot has no publishable threads");
      return "published" as const;
    }
    yield* Effect.logInfo("publishing active agent activity snapshot", {
      count: activeThreadIds.size,
    });
    yield* Effect.forEach(activeThreadIds, enqueueThreadPublish, { discard: true });
    yield* worker.drain;
    return "published" as const;
  });

  // Many environments never link, so while unlinked the retry backs off from 5
  // s to 60 s. A linked environment keeps the 5 s retry, because `t3 connect
  // publish` can turn publishing on from another process. Keep this untraced:
  // an unlinked environment can retry for the lifetime of the process.
  const publishActiveThreadsWhenConfigured = Effect.fnUntraced(function* (
    logEnabledWhenReady: boolean,
  ) {
    let unlinkedRetryDelayMs = 5_000;
    while (true) {
      const result = yield* catchUpIdle.close.pipe(
        Effect.andThen(publishActiveThreadsUnsafe),
        Effect.orElseSucceed(() => "failed" as const),
        Effect.tap((outcome) => {
          if (outcome !== "published" || !logEnabledWhenReady) return Effect.void;
          return readRelayConfig.pipe(
            Effect.orElseSucceed(() => null),
            Effect.flatMap((relayConfig) =>
              Effect.logInfo("agent activity publishing enabled after link reconciliation", {
                relayUrl: relayConfig?.url,
              }),
            ),
          );
        }),
        Effect.ensuring(catchUpIdle.open),
      );
      if (result === "published") {
        logEnabledWhenReady = false;
        unlinkedRetryDelayMs = 5_000;
        yield* Queue.take(catchUpRequests);
        continue;
      }
      const retryDelayMs = result === "unlinked" ? unlinkedRetryDelayMs : 5_000;
      yield* Effect.race(Effect.sleep(retryDelayMs), Queue.take(catchUpRequests));
      if (result === "unlinked") {
        unlinkedRetryDelayMs = Math.min(unlinkedRetryDelayMs * 2, 60_000);
      }
    }
  });

  const localFeedLock = yield* Semaphore.make(1);
  const retainLocalFeed = localFeedLock.withPermits(1)(
    Effect.gen(function* () {
      if (localFeed !== undefined) {
        localFeed.subscribers += 1;
        return localFeed;
      }
      const feed: LocalActivityFeed = {
        announced: makeAnnouncedActivity(),
        states: new Map(),
        updates: yield* PubSub.unbounded<LocalActivityUpdate>(),
        sequence: 0,
        subscribers: 1,
      };
      // Set before the read, so a thread that changes during it still reaches the feed.
      localFeed = feed;
      const activeThreadIds = yield* readActiveThreadIds.pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("agent activity feed catch-up failed", {
            cause: Cause.pretty(cause),
          }).pipe(Effect.as([])),
        ),
      );
      yield* Effect.forEach(activeThreadIds, worker.enqueue, { discard: true });
      return feed;
    }),
  );
  const releaseLocalFeed = (feed: LocalActivityFeed) =>
    Effect.sync(() => {
      feed.subscribers -= 1;
      if (feed.subscribers === 0 && localFeed === feed) localFeed = undefined;
    });

  const subscribeAgentActivity: AgentAwarenessRelay["Service"]["subscribeAgentActivity"] =
    Effect.gen(function* () {
      const feed = yield* Effect.acquireRelease(retainLocalFeed, releaseLocalFeed);
      const subscription = yield* PubSub.subscribe(feed.updates);
      // Catch-up lands in `states`, so a subscriber never sees replayed threads as changes.
      yield* worker.drain;
      const sequence = feed.sequence;
      return {
        states: [...feed.states.values()],
        updates: Stream.fromSubscription(subscription).pipe(
          Stream.filter((update) => update.sequence > sequence),
          Stream.map((update) => update.event),
        ),
      };
    });

  schedulePublishConfirm = (threadId) => {
    const generation = linkGeneration;
    return Effect.forkIn(
      Effect.sleep("5 seconds").pipe(
        Effect.andThen(
          Effect.suspend(() =>
            generation === linkGeneration ? worker.enqueue(threadId) : Effect.void,
          ),
        ),
        Effect.catchCause((cause) =>
          Effect.logWarning("deferred agent activity confirmation failed", {
            threadId,
            cause: Cause.pretty(cause),
          }),
        ),
      ),
      scope,
    ).pipe(Effect.asVoid);
  };

  const start: AgentAwarenessRelay["Service"]["start"] = Effect.fn("AgentAwarenessRelay.start")(
    function* () {
      const [relayConfig, publishEnabled] = yield* Effect.all([
        readRelayConfig.pipe(Effect.orElseSucceed(() => null)),
        readPublishAgentActivityEnabled.pipe(Effect.orElseSucceed(() => false)),
      ]);
      const startupState = resolveAgentActivityPublishingStartupState({
        relayConfigured: relayConfig !== null,
        publishEnabled,
      });
      switch (startupState) {
        case "waiting-for-link":
          yield* Effect.logInfo(
            "agent activity publishing standby; waiting for T3 Connect link reconciliation",
          );
          break;
        case "disabled":
          yield* Effect.logInfo("agent activity publishing disabled by T3 Connect configuration");
          break;
        case "enabled":
          yield* Effect.logInfo("agent activity publishing enabled", {
            relayUrl: relayConfig?.url,
          });
          break;
      }
      yield* forkParked(
        Effect.sleep("1 second").pipe(
          Effect.andThen(publishActiveThreadsWhenConfigured(startupState !== "enabled")),
        ),
      );
      yield* forkParked(
        Effect.forever(
          Effect.sleep(RELAY_AGENT_ACTIVITY_HEARTBEAT_INTERVAL_MS).pipe(
            Effect.andThen(
              Effect.suspend(() => {
                // Only the relay's Live Activities go stale, so only its threads get a heartbeat.
                // Marked before any enqueue yields, so a thread that finishes meanwhile stays gone.
                const threadIds = [...relayAnnounced.heartbeatDue.keys()];
                for (const threadId of threadIds) relayAnnounced.heartbeatDue.set(threadId, true);
                return Effect.forEach(
                  [
                    ...threadIds,
                    ...relayAnnounced.waits.keys(),
                    ...(localFeed?.announced.waits.keys() ?? []),
                  ],
                  enqueueThreadPublish,
                  {
                    discard: true,
                  },
                );
              }),
            ),
            Effect.catchCause((cause) =>
              Effect.logWarning("agent activity heartbeat sweep failed", {
                cause: Cause.pretty(cause),
              }),
            ),
          ),
        ),
      );
      if (Option.isSome(bots)) {
        yield* forkParked(Stream.runForEach(bots.value.newsChanges, enqueueThreadPublish));
      }
      const isForegroundItem = makeForegroundWorkTracker();
      yield* forkParked(
        Stream.runForEach(threads.streamReactorEvents("withTurnItems"), (event) => {
          const threadId = eventThreadId(event);
          if (!shouldPublishAgentAwarenessEvent(event, isForegroundItem(event))) {
            return Effect.void;
          }
          return Effect.logDebug("agent activity publishing queued thread publish", {
            eventType: event.type,
            threadId,
          }).pipe(Effect.andThen(enqueueThreadPublish(threadId)));
        }),
      );
    },
  );

  return AgentAwarenessRelay.of({
    publishThread,
    drain: catchUpIdle.await.pipe(Effect.andThen(worker.drain)),
    requestCatchUp: Effect.fn("AgentAwarenessRelay.requestCatchUp")(function () {
      return Queue.offer(catchUpRequests, undefined).pipe(Effect.asVoid);
    }),
    forgetLink,
    start,
    subscribeAgentActivity,
  });
});

/** @public */
export const make = Effect.gen(function* () {
  const threads = yield* ThreadManagement.ThreadManagementService;
  const projects = yield* ProjectService.ProjectService;
  return yield* makeWithSource({ threads, projects });
});

export const layer = Layer.effect(AgentAwarenessRelay, make);
