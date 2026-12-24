import { AttachmentCreateUploadUrlInput } from "@t3tools/contracts/assets";
import type { BotId, EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  type Bot,
  BotError,
  type BotLinkedListResult,
  type BotCallFailureReason,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import type { OrchestrationV2DomainEvent } from "@t3tools/contracts/orchestrationV2";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import type { PeerLinkName } from "@t3tools/contracts/peerLink";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FiberMap from "effect/FiberMap";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Random from "effect/Random";
import * as Schema from "effect/Schema";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as Schedule from "effect/Schedule";
import * as Scope from "effect/Scope";
import * as Stream from "effect/Stream";
import * as HttpBody from "effect/http/HttpBody";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";

import { attachmentUploadFor, stageAttachmentBytes } from "../assets/AttachmentUpload.ts";
import {
  type BotRequestAnswer,
  type BotSecretValues,
  secretCardNote,
} from "../bots/botRequests.ts";
import * as BotService from "../bots/BotService.ts";
import * as BotStore from "../bots/BotStore.ts";
import type { LinkedDelivery } from "../bots/botThreadNotesStore.ts";
import {
  isUserWritten,
  openedRequestWake,
  remotePendingKey,
  requestCardText,
  sentToUserWake,
  userMessageWake,
} from "../bots/sessionWatch.ts";
import * as ServerConfig from "../config.ts";
import * as ServerEnvironment from "../environment/ServerEnvironment.ts";
import * as DocumentText from "../provider/DocumentText.ts";
import type * as McpInvocationContext from "../mcp/McpInvocationContext.ts";
import type { McpAttachmentInput } from "../mcp/toolkits/attachment/input.ts";
import { AttachmentToolkit } from "../mcp/toolkits/attachment/tools.ts";
import {
  BotPeerAnswerRequestTool,
  BotPeerAnswerTool,
  BotPeerGiveSecretTool,
  BotPeerListTool,
  BotPeerMessageTool,
  BotPeerNoteTool,
  BotPeerTagTool,
  BotPeerWakeTool,
} from "../mcp/toolkits/bots/peerTools.ts";
import { OrchestratorToolkit } from "../mcp/toolkits/orchestrator/tools.ts";
import * as PeerForwarding from "./PeerForwarding.ts";
import * as PeerLinks from "./PeerLinks.ts";
import * as PeerThreadRelay from "./PeerThreadRelay.ts";
import { makeLinkedWakeDelivery } from "./linkedWakeDelivery.ts";

/** One answer wait there; short enough to survive any route, as `t3_thread_wait` is. */
const ANSWER_WAIT_MS = 30_000;
/** Past this the asker hears there is no answer. A request holds its answer up to two hours. */
const ANSWER_FOLLOW_MAX = Duration.hours(6);
/** How long a listing waits on one machine before calling it unreachable. */
const LIST_TIMEOUT = Duration.seconds(8);
/**
 * How often bots' watched sessions on linked machines that are not followed live are read there,
 * as while the link is down; no model runs for it.
 */
const WATCH_POLL = Duration.seconds(45);
const WATCH_POLL_MAX_BACKOFF_MS = 10 * 60 * 1000;
/** Failed reads in a row before a machine counts as lost, so one dropped read wakes nobody. */
const WATCH_LOST_AFTER = 3;
const WATCH_READ = { limit: 5, runLimit: 3, view: "messages", maxCharsPerItem: 2_000 } as const;
const LIVE_RETRY_MIN = Duration.seconds(5);
const LIVE_RETRY_MAX = Duration.minutes(5);
const RUN_ENDED: ReadonlySet<string> = new Set(["completed", "failed", "interrupted", "cancelled"]);

/**
 * A live event in a watched session that needs a read there to wake its bots: a run's end (for
 * its reply) or the user setting it aside. Requests, mid-run messages and the user's messages
 * wake them from the event itself, with no read.
 */
const readsForBots = (event: OrchestrationV2DomainEvent) =>
  (event.type === "run.updated" && RUN_ENDED.has(event.payload.status)) ||
  event.type === "thread.archived" ||
  event.type === "thread.settled" ||
  event.type === "thread.snoozed";

/** Recent message bodies and request cards each stream keeps, for the wakes that quote them. */
const LIVE_TEXTS_KEPT = 16;

const remember = (memory: Map<string, string>, key: string, value: string) => {
  memory.delete(key);
  memory.set(key, value);
  if (memory.size > LIVE_TEXTS_KEPT) memory.delete(memory.keys().next().value ?? key);
};

/** The bots of one linked machine, or why they could not be listed. */
export type RemoteBotListing = {
  readonly machine: string;
  readonly environmentId: EnvironmentId;
} & (
  | {
      readonly bots: ReadonlyArray<{
        readonly id: BotId;
        readonly name: string;
        readonly pet: BotPetId;
        readonly job: string;
        readonly paused: boolean;
      }>;
    }
  | { readonly unreachable: string }
);

const failure = (code: OrchestratorMcpFailure["code"], message: string) =>
  new OrchestratorMcpFailure({ code, message });

/**
 * Bots on linked machines, for a bot here: listing them and messaging one over the link, the
 * machine there staying in charge of its bots (their pause, limits and Bots setting) through
 * its `bot_peer_*` tools. An answer is collected from there, since a link only calls one way,
 * and given to the asking bot here as a local bot's answer is.
 */
export interface RemoteBotsShape {
  /** Every linked machine's bots; none while Linked environments is off. */
  readonly list: (
    scope: McpInvocationContext.McpInvocationScope,
  ) => Effect.Effect<ReadonlyArray<RemoteBotListing>>;
  /**
   * Asks a bot on a linked machine: on `machine` (its name or environment id), or on the one
   * linked machine with a bot of that name.
   */
  readonly message: (
    scope: McpInvocationContext.McpInvocationScope,
    input: {
      readonly from: Bot;
      readonly to: string;
      readonly machine: string | undefined;
      readonly text: string;
      readonly files: ReadonlyArray<string>;
      /** How many bot requests deep it goes, for the limits there. */
      readonly depth: number;
    },
  ) => Effect.Effect<
    { readonly deliveredTo: string; readonly machine: string },
    OrchestratorMcpFailure
  >;
  /**
   * Starts a bot's watch of a thread on a linked machine, read there once for its title and
   * state; this service then follows it live over the link and wakes the bot as a watch here
   * does. `scope` is the bot's own call; without one, the bot's thread reads it.
   */
  readonly watch: (
    scope: McpInvocationContext.McpInvocationScope | undefined,
    input: {
      readonly bot: Bot;
      readonly environmentId: EnvironmentId;
      readonly threadId: ThreadId;
      readonly goal?: string | null | undefined;
      /** The bot just launched it there. */
      readonly startedByBot?: boolean;
    },
  ) => Effect.Effect<
    { readonly threadId: ThreadId; readonly title: string; readonly machine: string },
    OrchestratorMcpFailure
  >;
  /** Each linked machine's bots that answered, for the user to tag in threads here. */
  readonly linkedBots: () => Effect.Effect<BotLinkedListResult>;
  /**
   * The user's tag of a bot on a linked machine in a thread here. That machine cannot reach
   * this one, so the thread goes with the tag, and this server posts the answer and acts on it.
   */
  readonly tagThere: (input: {
    readonly threadId: ThreadId;
    readonly environmentId: EnvironmentId;
    readonly to: string;
    readonly text: string;
  }) => Effect.Effect<{ readonly noteId: string }, BotError>;
  /** The user's tag of a bot here in a thread on a linked machine, which it reaches over the link. */
  readonly tagInto: (input: {
    readonly bot: Bot;
    readonly environmentId: EnvironmentId;
    readonly threadId: ThreadId;
    readonly text: string;
  }) => Effect.Effect<{ readonly noteId: string }, BotError>;
  /** `bot_answer_request` for a session the bot watches on a linked machine, answered there. */
  readonly answerRequest: (
    bot: Bot,
    input: BotRequestAnswer,
  ) => Effect.Effect<{ readonly logged: string }, OrchestratorMcpFailure>;
  /**
   * `bot_give_secret` for a session the bot watches on a linked machine: its secrets are read
   * here and fill the card there, never reaching the model.
   */
  readonly giveSecret: (
    bot: Bot,
    input: BotSecretValues,
  ) => Effect.Effect<{ readonly logged: string }, OrchestratorMcpFailure>;
}

/**
 * Only the server's bot threads reach other machines' bots; the CLI and tests that build the MCP
 * tools without peer links get this default, which lists none and refuses a message.
 */
export const RemoteBots = Context.Reference<RemoteBotsShape>("t3/peer/RemoteBots", {
  defaultValue: () => ({
    list: () => Effect.succeed([]),
    message: () =>
      Effect.fail(
        failure("capability_denied", "Bots on other machines cannot be reached from here."),
      ),
    watch: () =>
      Effect.fail(
        failure("capability_denied", "Sessions on other machines cannot be watched from here."),
      ),
    linkedBots: () => Effect.succeed({ machines: [] }),
    tagThere: () =>
      Effect.fail(new BotError({ message: "Bots on other machines cannot be reached from here." })),
    tagInto: () =>
      Effect.fail(
        new BotError({ message: "Sessions on other machines cannot be reached from here." }),
      ),
    answerRequest: () =>
      Effect.fail(
        failure("capability_denied", "Sessions on other machines cannot be answered from here."),
      ),
    giveSecret: () =>
      Effect.fail(
        failure("capability_denied", "Sessions on other machines cannot be answered from here."),
      ),
  }),
});

/** A refusal there, which retrying cannot change: the link, the bot or the request is gone. */
const isFinal = (error: OrchestratorMcpFailure) =>
  error.code === "capability_denied" || error.code === "invalid_request";

const sameName = (a: string, b: string) =>
  a.localeCompare(b, undefined, { sensitivity: "base" }) === 0;

const decodeUploadInput = Schema.decodeUnknownEffect(AttachmentCreateUploadUrlInput);

// A peer from before wakes carried an id refuses the argument; it gets the wake without one.
const refusesWakeId = (error: OrchestratorMcpFailure) =>
  error.code === "invalid_request" &&
  /^Invalid parameters for tool 'bot_peer_wake': Unknown arguments? .*"id"/.test(error.message);

const NOT_LINKED_HINT =
  "Only machines linked to this one are reachable: ask the user to link it, or call `t3_environment_link`.";

const make = Effect.gen(function* () {
  const forwarding = yield* PeerForwarding.PeerForwarding;
  const links = yield* PeerLinks.PeerLinks;
  const relay = yield* PeerThreadRelay.PeerThreadRelay;
  const bots = yield* BotService.BotService;
  const store = yield* BotStore.BotStore;
  const hereId = yield* ServerEnvironment.ServerEnvironment.pipe(
    Effect.flatMap((environment) => environment.getEnvironmentId),
  );
  const httpClient = yield* HttpClient.HttpClient;
  const fileSystem = yield* FileSystem.FileSystem;
  // Answer followers live as long as this service.
  const followers = yield* Scope.Scope;
  const stagingContext = yield* Effect.context<
    | DocumentText.DocumentText
    | FileSystem.FileSystem
    | Path.Path
    | SecureRandom.SecureRandom
    | ServerConfig.ServerConfig
  >();

  const linkedMachines = links.names.pipe(
    Effect.mapError((error) => failure("orchestration_error", error.message)),
  );

  /** Calls made for the user here, not for a thread: listing and tagging linked machines' bots. */
  const userScope: McpInvocationContext.McpInvocationScope = {
    environmentId: hereId,
    requestNamespace: "bot-tag",
    thread: undefined,
    client: undefined,
    capabilities: new Set(["orchestration"]),
    issuedAt: 0,
  };

  // A change in a thread here that a linked machine's bot watches, told to that bot there.
  const queuedWakes = yield* bots.linkedWakes;
  const wakes = yield* makeLinkedWakeDelivery({
    store,
    state: Effect.fn("RemoteBots.linkedMachineState")(function* (environmentId: EnvironmentId) {
      if (links.disabled !== undefined) return "off";
      const link = yield* links.get(environmentId).pipe(Effect.option);
      // Unreadable now, so tried again later.
      if (Option.isNone(link)) return "off";
      if (Option.isNone(link.value)) return "unlinked";
      // An expired link may be renewed; until then the wakes wait, as for a machine that is off.
      const expired = DateTime.isLessThanOrEqualTo(link.value.value.expiresAt, yield* DateTime.now);
      return expired ? "off" : "ready";
    }),
    send: (environmentId, wake) => {
      const send = (params: { readonly id?: string; readonly to: string; readonly text: string }) =>
        forwarding.call(userScope, BotPeerWakeTool, environmentId, params);
      return send({ id: wake.id, to: wake.botName, text: wake.text }).pipe(
        Effect.catchIf(refusesWakeId, () => send({ to: wake.botName, text: wake.text })),
        Effect.asVoid,
      );
    },
    isFinal,
  });

  /** Forgets an answer this server no longer collects; a restart before this collects it again. */
  const forget = (pendingId: string | undefined) =>
    pendingId === undefined
      ? Effect.void
      : store.removeLinkedDeliveries([pendingId]).pipe(Effect.ignoreCause({ log: true }));

  /** Keeps an answer being collected, so a restart picks it up again. */
  const keepPending = (environmentId: EnvironmentId, delivery: LinkedDelivery) =>
    store.addLinkedDelivery(environmentId, delivery).pipe(
      Effect.catch((error) =>
        Effect.logWarning("Could not save an answer to collect from a linked machine", {
          error: error.message,
        }).pipe(Effect.as(undefined)),
      ),
    );

  const listMachine = (scope: McpInvocationContext.McpInvocationScope, link: PeerLinkName) =>
    forwarding.call(scope, BotPeerListTool, link.environmentId, {}).pipe(
      Effect.timeoutOrElse({
        duration: LIST_TIMEOUT,
        orElse: () => Effect.fail(failure("orchestration_error", "It did not answer in time.")),
      }),
      Effect.tap(() => wakes.reached(link.environmentId)),
      Effect.map(({ bots: listed }): RemoteBotListing => ({
        machine: link.label,
        environmentId: link.environmentId,
        bots: listed,
      })),
      Effect.catch((error) =>
        Effect.succeed<RemoteBotListing>({
          machine: link.label,
          environmentId: link.environmentId,
          unreachable: error.message,
        }),
      ),
    );

  const list: RemoteBotsShape["list"] = Effect.fn("RemoteBots.list")(function* (scope) {
    if (links.disabled !== undefined) return [];
    const machines = yield* linkedMachines.pipe(Effect.orElseSucceed(() => []));
    return yield* Effect.forEach(machines, (link) => listMachine(scope, link), {
      concurrency: "unbounded",
    });
  });

  /**
   * The linked machine a message goes to, named or found by its bot's name. A miss names the
   * machines that could not be listed, where the bot may be.
   */
  const resolveMachine = Effect.fn("RemoteBots.resolveMachine")(function* (
    scope: McpInvocationContext.McpInvocationScope,
    to: string,
    machine: string | undefined,
  ) {
    const miss = (error: OrchestratorMcpFailure, unreachable: ReadonlyArray<string> = []) =>
      Effect.fail({ error, unreachable });
    if (links.disabled !== undefined) return yield* miss(PeerForwarding.linkedEnvironmentsOff);
    const machines = yield* linkedMachines.pipe(
      Effect.mapError((error) => ({ error, unreachable: [] })),
    );
    if (machine !== undefined) {
      const named = machines.find(
        (link) => link.environmentId === machine || sameName(link.label, machine),
      );
      if (named !== undefined) return { ...named, pet: undefined };
      const linked = machines.map((link) => link.label).join(", ");
      return yield* miss(
        failure(
          "invalid_request",
          `No machine named "${machine}" is linked to this one${linked === "" ? "" : ` (linked: ${linked})`}. ${NOT_LINKED_HINT}`,
        ),
      );
    }
    const listings = yield* list(scope);
    const holding = listings.flatMap((listing) => {
      const bot =
        "bots" in listing
          ? listing.bots.find((candidate) => candidate.id === to || sameName(candidate.name, to))
          : undefined;
      return bot === undefined ? [] : [{ listing, pet: bot.pet }];
    });
    const [only, ...more] = holding;
    if (only !== undefined && more.length === 0)
      return {
        environmentId: only.listing.environmentId,
        label: only.listing.machine,
        pet: only.pet,
      };
    if (only !== undefined)
      return yield* miss(
        failure(
          "invalid_request",
          `Bots named "${to}" are on ${holding.map(({ listing }) => listing.machine).join(" and ")}. Pass \`machine\`.`,
        ),
      );
    const unreachable = listings.flatMap((listing) =>
      "unreachable" in listing ? [listing.machine] : [],
    );
    return yield* miss(
      failure(
        "invalid_request",
        `No bot named "${to}" is here or on a linked machine.${
          unreachable.length === 0
            ? ""
            : ` ${unreachable.join(", ")} could not be reached, so it may be there.`
        }${machines.length === 0 ? ` ${NOT_LINKED_HINT}` : ""}`,
      ),
      unreachable,
    );
  });

  /** Puts a file the bot may send on that machine as a pending upload, through its signed route. */
  const upload = Effect.fn("RemoteBots.upload")(function* (
    scope: McpInvocationContext.McpInvocationScope,
    environmentId: EnvironmentId,
    file: { readonly path: string; readonly name: string },
  ) {
    const bytes = yield* fileSystem
      .readFile(file.path)
      .pipe(Effect.mapError(() => failure("invalid_request", `${file.name} could not be read.`)));
    const upload = attachmentUploadFor(file.name, bytes.byteLength);
    if (typeof upload === "string") return yield* failure("invalid_request", upload);
    const pending = yield* decodeUploadInput(upload).pipe(
      Effect.mapError(() => failure("invalid_request", `${file.name} cannot be sent.`)),
    );
    const prepared = yield* forwarding.call(
      scope,
      AttachmentToolkit.tools.t3_attachment_prepare_upload,
      environmentId,
      { upload: pending },
    );
    const resolved = yield* links
      .resolve(environmentId)
      .pipe(Effect.mapError((error) => failure("orchestration_error", error.message)));
    const response = yield* httpClient
      .execute(
        HttpClientRequest.post(`${resolved.url}${prepared.relativeUrl}`).pipe(
          HttpClientRequest.setBody(HttpBody.uint8Array(bytes, pending.mimeType)),
        ),
      )
      .pipe(
        Effect.mapError(() =>
          failure("orchestration_error", `The connection dropped while sending ${file.name}.`),
        ),
      );
    if (response.status !== 204)
      return yield* failure(
        "orchestration_error",
        `${file.name} was refused there (HTTP ${response.status}).`,
      );
    const attachment: typeof McpAttachmentInput.Type = {
      type: upload.type,
      id: prepared.attachmentId,
      name: upload.name,
      mimeType: upload.mimeType,
      sizeBytes: upload.sizeBytes,
    };
    return attachment;
  });

  /** Fetches the answer's files from there and stages them here for the asking bot. */
  const download = Effect.fn("RemoteBots.download")(function* (
    environmentId: EnvironmentId,
    files: ReadonlyArray<{ readonly name: string; readonly url: string }>,
  ) {
    if (files.length === 0) return [];
    const resolved = yield* links
      .resolve(environmentId)
      .pipe(Effect.mapError((error) => failure("orchestration_error", error.message)));
    return yield* Effect.forEach(files, (file) =>
      Effect.gen(function* () {
        const lost = failure("orchestration_error", `${file.name} could not be fetched.`);
        const response = yield* httpClient
          .execute(HttpClientRequest.get(`${resolved.url}${file.url}`))
          .pipe(Effect.mapError(() => lost));
        if (response.status !== 200) return yield* lost;
        const bytes = yield* response.arrayBuffer.pipe(Effect.mapError(() => lost));
        return yield* stageAttachmentBytes({ name: file.name, bytes: new Uint8Array(bytes) }).pipe(
          Effect.mapError((error) => failure("orchestration_error", error.message)),
          Effect.provideContext(stagingContext),
        );
      }),
    );
  });

  /**
   * Collects the answer there and gives it to the asking bot. A machine that stops answering is
   * waited for; a refusal, or no answer in `ANSWER_FOLLOW_MAX` since it was asked, still reaches
   * the asker. Its stored entry (`pendingId`) goes once the asker has heard.
   */
  const follow = (
    scope: McpInvocationContext.McpInvocationScope,
    input: {
      readonly asker: BotId;
      readonly environmentId: EnvironmentId;
      readonly from: { readonly name: string; readonly machine: string };
      readonly requestId: string;
      readonly pendingId: string | undefined;
      readonly within: Duration.Duration;
    },
  ) =>
    forwarding
      .call(scope, BotPeerAnswerTool, input.environmentId, {
        requestId: input.requestId,
        timeoutMs: ANSWER_WAIT_MS,
      })
      .pipe(
        Effect.retry({
          while: (error) => !isFinal(error),
          schedule: Schedule.exponential(Duration.seconds(2)).pipe(
            Schedule.modifyDelay(({ duration }) =>
              Effect.succeed(Duration.min(duration, Duration.minutes(5))),
            ),
          ),
        }),
        Effect.repeat({ until: (result) => result.status === "answered" }),
        Effect.timeoutOrElse({
          duration: input.within,
          orElse: () =>
            Effect.fail(failure("orchestration_error", "No answer came back in six hours.")),
        }),
        Effect.flatMap((result) =>
          result.status !== "answered"
            ? Effect.succeed({ text: "", attachments: [] })
            : download(input.environmentId, result.files).pipe(
                Effect.map((attachments) => ({ text: result.text, attachments })),
                Effect.catch((error) =>
                  Effect.succeed({
                    text: `${result.text}\n\n(Its files could not be attached: ${error.message})`,
                    attachments: [],
                  }),
                ),
              ),
        ),
        Effect.catch((error) =>
          Effect.succeed({
            text: `The answer could not be collected from ${input.from.machine}: ${error.message}`,
            attachments: [],
          }),
        ),
        Effect.flatMap(({ text, attachments }) =>
          bots.deliverRemoteAnswer({ to: input.asker, from: input.from, text, attachments }),
        ),
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not give a bot its answer from a linked machine", {
            asker: input.asker,
            cause,
          }),
        ),
        Effect.andThen(forget(input.pendingId)),
      );

  /** Why a bot there refused a message, from a fresh listing of that machine's bots. */
  const refusal = (
    scope: McpInvocationContext.McpInvocationScope,
    link: PeerLinkName,
    to: string,
  ): Effect.Effect<BotCallFailureReason | undefined> =>
    listMachine(scope, link).pipe(
      Effect.map((listing) => {
        if (!("bots" in listing)) return "unreachable";
        const bot = listing.bots.find(
          (candidate) => candidate.id === to || sameName(candidate.name, to),
        );
        return bot === undefined ? "not-found" : bot.paused ? "paused" : undefined;
      }),
    );

  const message: RemoteBotsShape["message"] = Effect.fn("RemoteBots.message")(
    function* (scope, input) {
      const caller = input.from.id;
      yield* bots.updateCall(caller, { name: input.to, phase: "calling" });
      const target = yield* resolveMachine(scope, input.to, input.machine).pipe(
        Effect.tapError(({ unreachable }) =>
          bots.updateCall(caller, {
            name: input.to,
            phase: "failed",
            reason: unreachable.length === 0 ? "not-found" : "unreachable",
            ...(unreachable.length === 1 ? { machine: unreachable[0] } : {}),
          }),
        ),
        Effect.mapError(({ error }) => error),
      );
      const called = {
        name: input.to,
        machine: target.label,
        ...(target.pet === undefined ? {} : { pet: target.pet }),
      };
      yield* bots.updateCall(caller, { ...called, phase: "calling" });
      const there = (error: OrchestratorMcpFailure) =>
        failure(error.code, `On ${target.label}: ${error.message}`);
      const sent = yield* Effect.gen(function* () {
        const files = yield* bots
          .resolveFiles({ bot: input.from, files: input.files })
          .pipe(Effect.mapError((error) => failure("invalid_request", error.message)));
        const attachments = yield* Effect.forEach(files, (file) =>
          upload(scope, target.environmentId, file),
        ).pipe(Effect.mapError(there));
        return yield* forwarding
          .call(scope, BotPeerMessageTool, target.environmentId, {
            from: input.from.name,
            to: input.to,
            text: input.text,
            ...(attachments.length === 0 ? {} : { files: attachments }),
            // Left out at 1, which is what machines older than the field assume.
            ...(input.depth > 1 ? { depth: input.depth } : {}),
          })
          .pipe(Effect.mapError(there));
      }).pipe(
        Effect.tapError((error) =>
          (isFinal(error)
            ? refusal(scope, target, input.to)
            : Effect.succeed("unreachable" as const)
          ).pipe(
            Effect.flatMap((reason) =>
              bots.updateCall(caller, {
                ...called,
                phase: "failed",
                ...(reason === undefined ? {} : { reason }),
              }),
            ),
          ),
        ),
      );
      yield* bots.updateCall(caller, { ...called, name: sent.deliveredTo, phase: "answering" });
      const asked = {
        asker: input.from.id,
        from: { name: sent.deliveredTo, machine: target.label },
        requestId: sent.requestId,
      };
      const pendingId = yield* keepPending(target.environmentId, { _tag: "answer", ...asked });
      yield* follow(scope, {
        ...asked,
        environmentId: target.environmentId,
        pendingId,
        within: ANSWER_FOLLOW_MAX,
      }).pipe(Effect.forkIn(followers));
      return { deliveredTo: sent.deliveredTo, machine: target.label };
    },
  );

  /** A bot's own thread, reading a session there for its watch while nobody calls. */
  const botScope = (bot: Bot): McpInvocationContext.McpInvocationScope => ({
    environmentId: hereId,
    requestNamespace: `bot-watch:${bot.id}`,
    thread: {
      threadId: bot.threadId,
      providerSessionId: `bot-watch:${bot.id}`,
      providerInstanceId: bot.modelSelection.instanceId,
    },
    client: undefined,
    capabilities: new Set(["orchestration"]),
    issuedAt: 0,
  });

  type Watched = {
    readonly bot: Bot;
    readonly environmentId: EnvironmentId;
    readonly machine: string;
    readonly threadId: ThreadId;
    /** A wake held back for it can go through now. */
    readonly retry?: boolean;
  };
  const liveKey = (watched: Pick<Watched, "environmentId" | "threadId">) =>
    `${watched.environmentId}:${watched.threadId}`;

  // Each machine's reads in a row that failed, and when it is read next.
  const reachability = new Map<
    EnvironmentId,
    { readonly failures: number; readonly nextAtMs: number; readonly lost: boolean }
  >();
  // One live stream per watched session there, and the ones open now, which need no polling.
  const liveStreams = yield* FiberMap.make<string>();
  const live = new Set<string>();
  // Sessions whose last read failed: the poll reads them even while their stream is open, so a
  // run that ended then still wakes the bot.
  const unread = new Set<string>();

  const readWatched = (watched: Watched) =>
    forwarding
      .readThread(botScope(watched.bot), watched.environmentId, {
        threadId: watched.threadId,
        ...WATCH_READ,
      })
      .pipe(
        Effect.flatMap((read) => {
          unread.delete(liveKey(watched));
          return bots.remoteSessionRead({
            environmentId: watched.environmentId,
            machine: watched.machine,
            read,
          });
        }),
        Effect.catch((error) => {
          if (error.code === "thread_not_found") return bots.remoteSessionGone(watched);
          unread.add(liveKey(watched));
          return Effect.logWarning("Could not read a watched session on a linked machine", {
            environmentId: watched.environmentId,
            threadId: watched.threadId,
            error: error.message,
          });
        }),
      );

  /**
   * Wakes a watched session's bots for what one live event shows, as a watch here wakes them:
   * a request it opens, a message its agent sends the user mid-run, the user writing in it, or
   * the bot's own follow-up, which makes the user's next message read as taking over. Untraced:
   * it runs for each event on the stream, inside `followLive`'s span.
   */
  const wakeFromEvent = Effect.fnUntraced(function* (
    watched: Watched,
    event: OrchestrationV2DomainEvent,
    texts: {
      readonly messages: Map<string, string>;
      readonly cards: Map<string, string>;
      runId: string | undefined;
    },
  ) {
    const { environmentId, threadId } = watched;
    const session = {
      environmentId,
      machine: watched.machine,
      threadId,
      title:
        watched.bot.sessions?.find((candidate) => candidate.threadId === threadId)?.title ??
        threadId,
    };
    if (event.type === "message.updated") {
      const message = event.payload;
      if (message.role === "assistant") remember(texts.messages, message.id, message.text);
      if (isUserWritten(message))
        yield* bots.remoteSessionWake({
          ...session,
          wakes: [userMessageWake(message.id, message.text)],
        });
      else if (message.role === "user" && message.linkedSender?.environmentId === hereId)
        yield* bots.remoteBotSent({
          environmentId,
          threadId,
          botThreadId: message.linkedSender.threadId,
          messageId: message.id,
        });
      return;
    }
    if (event.type === "turn-item.updated") {
      const item = event.payload;
      if (item.runId !== null) texts.runId = item.runId;
      const asked = requestCardText(item);
      if (asked !== undefined && "requestId" in item) remember(texts.cards, item.requestId, asked);
      const said = sentToUserWake(item, (id) => texts.messages.get(id));
      if (said !== null) yield* bots.remoteSessionWake({ ...session, wakes: [said] });
    }
    const opened = openedRequestWake(event, (requestId) => texts.cards.get(requestId));
    if (opened === null) return;
    yield* bots.remoteSessionWake({
      ...session,
      wakes: [opened],
      seen: [remotePendingKey(event.runId ?? texts.runId)],
      ...(event.type === "turn-item.updated" ? { note: secretCardNote(event.payload) } : {}),
    });
  });

  /**
   * Follows a watched session over the link as clients here read it, waking its bots as soon as
   * it ends a run, asks for input, messages the user, hears from the user or is set aside. A
   * dropped stream opens again with a backoff.
   */
  const followLive = Effect.fn("RemoteBots.followLive")(function* (watched: Watched) {
    const key = liveKey(watched);
    let retry = LIVE_RETRY_MIN;
    const texts = {
      messages: new Map<string, string>(),
      cards: new Map<string, string>(),
      runId: undefined as string | undefined,
    };
    while (true) {
      yield* relay
        .subscribe({
          environmentId: watched.environmentId,
          threadId: watched.threadId,
          acceptCompactTurnItems: true,
          acceptDedupedBodies: true,
        })
        .pipe(
          Stream.runForEach((item) =>
            Effect.gen(function* () {
              if (item.kind === "snapshot") {
                live.add(key);
                reachability.delete(watched.environmentId);
                yield* wakes.reached(watched.environmentId);
                retry = LIVE_RETRY_MIN;
                // Whatever changed before the stream opened.
                return yield* readWatched(watched);
              }
              if (item.kind !== "event") return;
              const { event } = item;
              if (event.type === "turn-item.updated")
                yield* bots.remoteSessionStep(watched.threadId, event.payload);
              if (event.type === "run.updated" && RUN_ENDED.has(event.payload.status))
                yield* bots.remoteSessionStep(watched.threadId, null);
              yield* wakeFromEvent(watched, event, texts);
              if (readsForBots(event)) yield* readWatched(watched);
            }),
          ),
          Effect.ignore,
          Effect.ensuring(
            Effect.suspend(() => {
              live.delete(key);
              return bots.remoteSessionStep(watched.threadId, null);
            }),
          ),
        );
      // Jittered, so streams that dropped together do not all reconnect at once.
      yield* Effect.sleep(Duration.times(retry, 0.5 + (yield* Random.next)));
      retry = Duration.min(Duration.times(retry, 2), LIVE_RETRY_MAX);
    }
  });

  /** One live stream per watched session, and none for a session no longer watched. */
  const followAll = Effect.fn("RemoteBots.followAll")(function* (watches: ReadonlyArray<Watched>) {
    const wanted = new Map(watches.map((watched) => [liveKey(watched), watched]));
    const stale = Array.from(liveStreams, ([key]) => key).filter((key) => !wanted.has(key));
    for (const key of stale) yield* FiberMap.remove(liveStreams, key);
    for (const [key, watched] of wanted) {
      yield* FiberMap.run(liveStreams, key, followLive(watched), { onlyIfMissing: true });
    }
  });

  const watch: RemoteBotsShape["watch"] = Effect.fn("RemoteBots.watch")(function* (scope, input) {
    if (links.disabled !== undefined) return yield* PeerForwarding.linkedEnvironmentsOff;
    const link = (yield* linkedMachines).find(
      (candidate) => candidate.environmentId === input.environmentId,
    );
    if (link === undefined)
      return yield* failure(
        "invalid_request",
        `No machine with that environmentId is linked to this one. ${NOT_LINKED_HINT}`,
      );
    const read = yield* forwarding
      .readThread(scope ?? botScope(input.bot), input.environmentId, {
        threadId: input.threadId,
        ...WATCH_READ,
      })
      .pipe(Effect.mapError((error) => failure(error.code, `On ${link.label}: ${error.message}`)));
    const session = yield* bots
      .watchThread({
        bot: input.bot,
        threadId: input.threadId,
        watching: true,
        ...(input.goal === undefined ? {} : { goal: input.goal }),
        remote: {
          environmentId: input.environmentId,
          machine: link.label,
          title: read.thread.title,
          projectId: read.thread.projectId,
          read,
          ...(input.startedByBot === true ? { startedByBot: true } : {}),
        },
      })
      .pipe(Effect.mapError((error) => failure("invalid_request", error.message)));
    yield* FiberMap.run(
      liveStreams,
      liveKey(input),
      followLive({
        bot: input.bot,
        environmentId: input.environmentId,
        machine: link.label,
        threadId: input.threadId,
      }),
      { onlyIfMissing: true },
    );
    return { threadId: session.threadId, title: session.title, machine: link.label };
  });

  /**
   * Keeps a live stream open for each watched session on linked machines, and reads the ones
   * without one when due (a machine down or too old to stream), so a lost machine is noticed.
   */
  const pollWatches = Effect.gen(function* () {
    if (links.disabled !== undefined) return yield* FiberMap.clear(liveStreams);
    const watches = yield* bots.remoteWatches().pipe(Effect.orElseSucceed(() => []));
    yield* followAll(watches);
    const unfollowed = watches.filter(
      (watched) => !live.has(liveKey(watched)) || unread.has(liveKey(watched)) || watched.retry,
    );
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const machines = new Set(unfollowed.map((watched) => watched.environmentId));
    for (const environmentId of reachability.keys()) {
      if (!machines.has(environmentId)) reachability.delete(environmentId);
    }
    for (const environmentId of machines) {
      const state = reachability.get(environmentId) ?? { failures: 0, nextAtMs: 0, lost: false };
      if (state.nextAtMs > nowMs) continue;
      const there = unfollowed.filter((watched) => watched.environmentId === environmentId);
      const machine = there[0]?.machine ?? String(environmentId);
      const threads = new Map(there.map((watched) => [watched.threadId, watched.bot]));
      let lostBecause: string | undefined;
      for (const [threadId, bot] of threads) {
        const read = yield* forwarding
          .readThread(botScope(bot), environmentId, { threadId, ...WATCH_READ })
          .pipe(Effect.result);
        if (read._tag === "Success") {
          unread.delete(liveKey({ environmentId, threadId }));
          yield* bots.remoteSessionRead({ environmentId, machine, read: read.success });
          continue;
        }
        if (read.failure.code === "thread_not_found") {
          yield* bots.remoteSessionGone({ environmentId, machine, threadId });
          continue;
        }
        // A thread gone or refused there is that thread's; any other failure is the machine's.
        if (
          read.failure.code === "orchestration_error" ||
          read.failure.code === "provider_unavailable"
        ) {
          lostBecause = read.failure.message;
          break;
        }
        yield* Effect.logWarning("Could not read a watched session on a linked machine", {
          environmentId,
          threadId,
          error: read.failure.message,
        });
      }
      if (lostBecause === undefined) {
        reachability.delete(environmentId);
        yield* wakes.reached(environmentId);
        continue;
      }
      const failures = state.failures + 1;
      const lost = failures >= WATCH_LOST_AFTER;
      if (lost && !state.lost)
        yield* bots.remoteContactLost({ environmentId, machine, reason: lostBecause });
      reachability.set(environmentId, {
        failures,
        nextAtMs:
          nowMs +
          Math.min(Duration.toMillis(WATCH_POLL) * 2 ** failures, WATCH_POLL_MAX_BACKOFF_MS),
        lost,
      });
    }
  });
  yield* pollWatches.pipe(
    Effect.catchCause((cause) =>
      Effect.logWarning("Could not read bots' watched sessions on linked machines", { cause }),
    ),
    Effect.repeat(Schedule.spaced(WATCH_POLL)),
    Effect.forkIn(followers),
  );

  const asBotError = (error: OrchestratorMcpFailure) => new BotError({ message: error.message });

  const linkedBots: RemoteBotsShape["linkedBots"] = Effect.fn("RemoteBots.linkedBots")(
    function* () {
      const listings = yield* list(userScope);
      return {
        machines: listings.flatMap((listing) =>
          "bots" in listing
            ? [
                {
                  environmentId: listing.environmentId,
                  machine: listing.machine,
                  bots: listing.bots.map(({ id, name, pet, paused }) => ({
                    id,
                    name,
                    pet,
                    paused,
                  })),
                },
              ]
            : [],
        ),
      };
    },
  );

  const linkFor = Effect.fn("RemoteBots.linkFor")(function* (environmentId: EnvironmentId) {
    if (links.disabled !== undefined)
      return yield* asBotError(PeerForwarding.linkedEnvironmentsOff);
    const link = (yield* linkedMachines.pipe(Effect.mapError(asBotError))).find(
      (candidate) => candidate.environmentId === environmentId,
    );
    if (link === undefined)
      return yield* new BotError({
        message: `That machine is not linked to this one. ${NOT_LINKED_HINT}`,
      });
    return link;
  });

  /** Waits there for a tag's answer, then posts it here and does what the bot asked. */
  const followTag = (input: {
    readonly threadId: ThreadId;
    readonly environmentId: EnvironmentId;
    readonly guest: { readonly name: string; readonly pet: string; readonly machine: string };
    readonly botThreadId: ThreadId;
    readonly requestId: string;
    readonly pendingId: string | undefined;
    readonly within: Duration.Duration;
  }) =>
    forwarding
      .call(userScope, BotPeerAnswerTool, input.environmentId, {
        requestId: input.requestId,
        timeoutMs: ANSWER_WAIT_MS,
      })
      .pipe(
        Effect.retry({
          while: (error) => !isFinal(error),
          schedule: Schedule.exponential(Duration.seconds(2)).pipe(
            Schedule.modifyDelay(({ duration }) =>
              Effect.succeed(Duration.min(duration, Duration.minutes(5))),
            ),
          ),
        }),
        Effect.repeat({ until: (result) => result.status === "answered" }),
        Effect.timeoutOrElse({
          duration: input.within,
          orElse: () =>
            Effect.fail(failure("orchestration_error", "No answer came back in six hours.")),
        }),
        Effect.flatMap((result) =>
          Effect.gen(function* () {
            if (result.status !== "answered") return;
            const tag = result.tag;
            if (tag?.send !== undefined)
              yield* bots.sendFromLinkedBot({
                threadId: input.threadId,
                text: tag.send,
                sender: {
                  environmentId: input.environmentId,
                  threadId: input.botThreadId,
                  title: input.guest.name,
                },
              });
            if (tag?.watch !== undefined)
              yield* bots.watchForLinkedBot({
                threadId: input.threadId,
                environmentId: input.environmentId,
                bot: input.guest,
                goal: tag.watch.goal,
              });
            yield* bots.postThreadNote({
              threadId: input.threadId,
              bot: input.guest,
              author: "bot",
              text: result.text.trim() === "" ? null : result.text,
              outcome: tag?.failed === true ? "failed" : "answered",
            });
          }),
        ),
        Effect.catch((error) =>
          bots.postThreadNote({
            threadId: input.threadId,
            bot: input.guest,
            author: "bot",
            text: `${input.guest.name}'s answer could not be collected from ${input.guest.machine}: ${error.message}`,
            outcome: "failed",
          }),
        ),
        Effect.catchCause((cause) =>
          Effect.logWarning("Could not post a linked machine's bot's answer", { cause }),
        ),
        Effect.andThen(forget(input.pendingId)),
      );

  const tagThere: RemoteBotsShape["tagThere"] = Effect.fn("RemoteBots.tagThere")(function* (input) {
    const link = yield* linkFor(input.environmentId);
    const thread = yield* bots.describeTaggedThread(input.threadId);
    const sent = yield* forwarding
      .call(userScope, BotPeerTagTool, link.environmentId, {
        to: input.to,
        threadId: input.threadId,
        title: thread.title,
        excerpt: thread.excerpt,
        text: input.text,
      })
      .pipe(
        Effect.mapError((error) => new BotError({ message: `On ${link.label}: ${error.message}` })),
      );
    const guest = { name: sent.deliveredTo, pet: sent.pet, machine: link.label };
    const { noteId } = yield* bots.postThreadNote({
      threadId: input.threadId,
      bot: guest,
      author: "user",
      text: input.text,
    });
    const tagged = {
      threadId: input.threadId,
      guest,
      botThreadId: sent.botThreadId,
      requestId: sent.requestId,
    };
    const pendingId = yield* keepPending(link.environmentId, { _tag: "tag", ...tagged });
    yield* followTag({
      ...tagged,
      environmentId: link.environmentId,
      pendingId,
      within: ANSWER_FOLLOW_MAX,
    }).pipe(Effect.forkIn(followers));
    return { noteId: noteId ?? "" };
  });

  const tagInto: RemoteBotsShape["tagInto"] = Effect.fn("RemoteBots.tagInto")(function* (input) {
    const link = yield* linkFor(input.environmentId);
    const scope = botScope(input.bot);
    const there = (error: OrchestratorMcpFailure) =>
      new BotError({ message: `On ${link.label}: ${error.message}` });
    const read = yield* forwarding
      .readThread(scope, link.environmentId, { threadId: input.threadId, limit: 1 })
      .pipe(Effect.mapError(there));
    const note = (params: {
      readonly author: "user" | "bot";
      readonly text?: string;
      readonly outcome?: "answered" | "failed";
    }) =>
      forwarding
        .call(scope, BotPeerNoteTool, link.environmentId, {
          threadId: input.threadId,
          name: input.bot.name,
          pet: input.bot.pet,
          ...params,
        })
        .pipe(Effect.mapError(there));
    const { noteId } = yield* note({ author: "user", text: input.text });
    yield* bots
      .wakeForTag({
        bot: input.bot,
        thread: {
          threadId: input.threadId,
          title: read.thread.title,
          machine: link.label,
          environmentId: link.environmentId,
        },
        text: input.text,
        target: {
          reply: (text, outcome) =>
            note({ author: "bot", ...(text === null ? {} : { text }), outcome }).pipe(
              Effect.asVoid,
            ),
          send: (text) =>
            forwarding
              .call(scope, OrchestratorToolkit.tools.t3_thread_send, link.environmentId, {
                environmentId: link.environmentId,
                threadId: input.threadId,
                message: text,
                mode: "auto",
              })
              .pipe(Effect.mapError(there), Effect.asVoid),
          watch: (goal) =>
            watch(scope, {
              bot: input.bot,
              environmentId: link.environmentId,
              threadId: input.threadId,
              ...(goal === null ? {} : { goal }),
            }).pipe(Effect.mapError(asBotError), Effect.asVoid),
        },
      })
      .pipe(
        Effect.tapError((error) =>
          note({ author: "bot", text: error.message, outcome: "failed" }).pipe(Effect.ignore),
        ),
      );
    return { noteId: noteId ?? "" };
  });

  /** The bot's watched session on a linked machine, and that machine's link. */
  const watchedThere = Effect.fn("RemoteBots.watchedThere")(function* (
    bot: Bot,
    threadId: ThreadId,
  ) {
    const session = yield* bots.session(bot.id, threadId).pipe(Effect.orElseSucceed(() => null));
    if (session?.environmentId === undefined || !session.watching)
      return yield* failure(
        "invalid_request",
        "You can only answer in a session you watch. Tell the user what it needs instead.",
      );
    if (links.disabled !== undefined) return yield* PeerForwarding.linkedEnvironmentsOff;
    const { environmentId } = session;
    const link = (yield* linkedMachines).find(
      (candidate) => candidate.environmentId === environmentId,
    );
    if (link === undefined)
      return yield* failure(
        "invalid_request",
        `${session.machine ?? "Its machine"} is no longer linked to this one. ${NOT_LINKED_HINT}`,
      );
    return link;
  });

  const logThere = (bot: Bot, machine: string, logged: string) => {
    const line = `On ${machine}: ${logged}`;
    return bots.logRemoteAnswer({ bot, logged: line }).pipe(
      Effect.catch((error) =>
        Effect.logWarning("Could not log a bot's answer on a linked machine", {
          botId: bot.id,
          error: error.message,
        }),
      ),
      Effect.as({ logged: line }),
    );
  };

  const answerRequest: RemoteBotsShape["answerRequest"] = Effect.fn("RemoteBots.answerRequest")(
    function* (bot, input) {
      const link = yield* watchedThere(bot, input.threadId);
      const { logged } = yield* forwarding
        .call(botScope(bot), BotPeerAnswerRequestTool, link.environmentId, input)
        .pipe(
          Effect.mapError((error) => failure(error.code, `On ${link.label}: ${error.message}`)),
        );
      return yield* logThere(bot, link.label, logged);
    },
  );

  const giveSecret: RemoteBotsShape["giveSecret"] = Effect.fn("RemoteBots.giveSecret")(
    function* (bot, input) {
      const link = yield* watchedThere(bot, input.threadId);
      const { values, given } = yield* bots
        .readSecrets(bot, input)
        .pipe(Effect.mapError((error) => failure("invalid_request", error.message)));
      const { title } = yield* forwarding
        .call(botScope(bot), BotPeerGiveSecretTool, link.environmentId, values)
        .pipe(
          Effect.mapError((error) => failure(error.code, `On ${link.label}: ${error.message}`)),
        );
      return yield* logThere(bot, link.label, `Gave ${given.join(", ")} to "${title}".`);
    },
  );

  yield* Stream.runForEach(Stream.fromSubscription(queuedWakes), wakes.queued).pipe(
    Effect.forkIn(followers),
  );

  // Answers a restart cut short are collected again, in what is left of their time.
  yield* Effect.gen(function* () {
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    for (const entry of yield* store.listLinkedDeliveries()) {
      const { delivery, environmentId } = entry;
      const within = Duration.millis(
        Math.max(0, Duration.toMillis(ANSWER_FOLLOW_MAX) - (nowMs - entry.createdAtMs)),
      );
      const resumed = { environmentId, pendingId: entry.id, within };
      if (delivery._tag === "tag") {
        yield* followTag({ ...delivery, ...resumed }).pipe(Effect.forkIn(followers));
        continue;
      }
      if (delivery._tag !== "answer") continue;
      const asker = yield* store.get(delivery.asker).pipe(Effect.orElseSucceed(() => null));
      if (asker === null) {
        yield* forget(entry.id);
        continue;
      }
      yield* follow(botScope(asker), { ...delivery, ...resumed }).pipe(Effect.forkIn(followers));
    }
  }).pipe(
    Effect.catch((error) =>
      Effect.logWarning("Could not resume collecting answers from linked machines", {
        error: error.message,
      }),
    ),
  );

  return {
    list,
    message,
    watch,
    linkedBots,
    tagThere,
    tagInto,
    answerRequest,
    giveSecret,
  } satisfies RemoteBotsShape;
});

export const layer = Layer.effect(RemoteBots, make);
