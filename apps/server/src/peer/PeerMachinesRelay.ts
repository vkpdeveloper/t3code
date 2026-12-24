import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  type LinkedMachinesStreamEvent,
  MachinesStreamEvent,
} from "@t3tools/contracts/machineAgent";
import { PEER_LINK_MACHINES_STREAM_ROUTE, type PeerLinkName } from "@t3tools/contracts/peerLink";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as Exit from "effect/Exit";
import * as FiberMap from "effect/FiberMap";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Queue from "effect/Queue";
import * as Ref from "effect/Ref";
import * as Result from "effect/Result";
import * as Schema from "effect/Schema";
import type * as Scope from "effect/Scope";
import * as Stream from "effect/Stream";
import * as Sse from "effect/encoding/Sse";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";

import * as McpInvocationContext from "../mcp/McpInvocationContext.ts";
import * as PeerLinks from "./PeerLinks.ts";

/**
 * The linked environment sends a heartbeat every 20 seconds, so a stream this quiet has lost its
 * connection without closing it.
 */
const SILENT_STREAM_TIMEOUT = Duration.seconds(75);
/** Links are stored here with no change signal, so a watcher re-reads them this often. */
const LINKS_RECHECK_INTERVAL = Duration.seconds(10);
const MIN_RETRY = Duration.seconds(5);
const MAX_RETRY = Duration.seconds(30);

/** Why a link's machines cannot be relayed right now, as the client shows it. */
class LinkMachinesUnavailable extends Schema.TaggedError<LinkMachinesUnavailable>()(
  "LinkMachinesUnavailable",
  { message: Schema.String },
) {}

/**
 * Relays the machines of the environments this one is linked to, so a client of this environment
 * sees them without its own connection to each. Only the links' own cards: a linked environment
 * never serves what it relays, so links cannot loop.
 */
export class PeerMachinesRelay extends Context.Service<
  PeerMachinesRelay,
  {
    /**
     * The current links, then each link's machine events as its own clients see them. A link
     * that stops answering is reported and retried; the stream itself never fails. Every
     * connection to a peer closes when the client stops listening.
     */
    readonly stream: Stream.Stream<LinkedMachinesStreamEvent>;
  }
>()("t3/peer/PeerMachinesRelay") {}

const decodeEvent = Schema.decodeUnknownOption(
  Schema.fromJsonString(Schema.toCodecJson(MachinesStreamEvent)),
);
const decodeRefusal = Schema.decodeUnknownOption(Schema.Struct({ error: Schema.String }));

const unavailable = (message: string) => new LinkMachinesUnavailable({ message });
const didNotAnswer = (label: string) => unavailable(`${label} did not answer.`);

const refusalMessage = (status: number, code: string | undefined, label: string) => {
  if (status === 404) {
    return `${label} runs a T3 Code version that does not share its machines over a link. Update it to see its machines from here.`;
  }
  if (status === 401 || status === 403) {
    return code === "linked_environments_off"
      ? `${label} has linked environments turned off. If it runs an older T3 Code version, update it or turn them on in its Settings, under Labs.`
      : `${label} refused. Its link may have been revoked there; link it again.`;
  }
  return `${label} did not answer.`;
};

const sameLinks = (left: ReadonlyArray<PeerLinkName>, right: ReadonlyArray<PeerLinkName>) =>
  left.length === right.length &&
  left.every(
    (link, index) =>
      link.environmentId === right[index]?.environmentId && link.label === right[index]?.label,
  );

const make = Effect.gen(function* () {
  const links = yield* PeerLinks.PeerLinks;
  const httpClient = yield* HttpClient.HttpClient;

  /** Relays one link's machine stream until it ends, which is always a failure saying why. */
  const relayOnce = Effect.fn("PeerMachinesRelay.relayOnce")(function* (
    link: PeerLinkName,
    emit: (event: MachinesStreamEvent) => Effect.Effect<void>,
  ): Effect.fn.Return<never, LinkMachinesUnavailable, Scope.Scope> {
    const { environmentId, label } = link;
    const resolved = yield* links
      .resolve(environmentId)
      .pipe(Effect.mapError((error) => unavailable(error.message)));
    if (resolved.capabilities.linkMachinesStream !== true) {
      return yield* unavailable(refusalMessage(404, undefined, label));
    }
    const timeout = PeerLinks.probeTimeout(resolved.url);
    const response = yield* HttpClient.withScope(httpClient)
      .execute(
        HttpClientRequest.get(`${resolved.url}${PEER_LINK_MACHINES_STREAM_ROUTE}`).pipe(
          HttpClientRequest.setHeaders({ authorization: `Bearer ${resolved.token}` }),
        ),
      )
      .pipe(
        // Bounds the headers only: an open stream stays quiet between samples.
        Effect.timeout(timeout),
        Effect.mapError(() => didNotAnswer(label)),
      );
    if (response.status !== 200) {
      const refusal = yield* response.json.pipe(
        Effect.timeout(timeout),
        Effect.map(decodeRefusal),
        Effect.orElseSucceed(() => Option.none()),
      );
      const message = refusalMessage(response.status, Option.getOrUndefined(refusal)?.error, label);
      yield* links.recordOutcome(environmentId, { error: message });
      return yield* unavailable(message);
    }
    yield* links.recordOutcome(environmentId, { error: null });
    // A peer renews a link each time it is used, and says when it now ends.
    const renewed = Option.flatMap(
      Option.fromNullishOr(response.headers[McpInvocationContext.LINK_EXPIRES_AT_HEADER]),
      DateTime.make,
    );
    if (Option.isSome(renewed)) yield* links.recordExpiry(environmentId, renewed.value);
    yield* response.stream.pipe(
      Stream.timeoutOrElse({
        duration: SILENT_STREAM_TIMEOUT,
        orElse: () => Stream.fail(didNotAnswer(label)),
      }),
      Stream.decodeText,
      Stream.pipeThroughChannel(Sse.decode()),
      // An event this version cannot read, as from a newer peer, is skipped.
      Stream.filterMap((event) => {
        const decoded = decodeEvent(event.data);
        return Option.isSome(decoded) ? Result.succeed(decoded.value) : Result.failVoid;
      }),
      Stream.mapError((error) =>
        error._tag === "LinkMachinesUnavailable" ? error : didNotAnswer(label),
      ),
      Stream.runForEach(emit),
    );
    return yield* didNotAnswer(label);
  }, Effect.scoped);

  /** Keeps one link relayed, reporting each time it stops and trying again with a backoff. */
  const watch = Effect.fn("PeerMachinesRelay.watch")(function* (
    link: PeerLinkName,
    offer: (event: LinkedMachinesStreamEvent) => Effect.Effect<void>,
  ) {
    let retry = MIN_RETRY;
    while (true) {
      const delivered = yield* Ref.make(false);
      const exit = yield* Effect.exit(
        relayOnce(link, (event) =>
          Ref.set(delivered, true).pipe(
            Effect.andThen(offer({ type: "machines", environmentId: link.environmentId, event })),
          ),
        ),
      );
      if (yield* Ref.get(delivered)) retry = MIN_RETRY;
      const failure = Exit.isFailure(exit) ? Option.getOrNull(Exit.findErrorOption(exit)) : null;
      yield* offer({
        type: "unreachable",
        environmentId: link.environmentId,
        message: failure?.message ?? `${link.label} did not answer.`,
      });
      yield* Effect.sleep(retry);
      retry = Duration.min(Duration.times(retry, 2), MAX_RETRY);
    }
  });

  const stream = Stream.callback<LinkedMachinesStreamEvent>((queue) =>
    Effect.gen(function* () {
      const offer = (event: LinkedMachinesStreamEvent) =>
        Queue.offer(queue, event).pipe(Effect.asVoid);
      const watchers = yield* FiberMap.make<EnvironmentId>();
      let current: ReadonlyArray<PeerLinkName> | null = null;

      const sync = Effect.fn("PeerMachinesRelay.sync")(function* () {
        const next =
          links.disabled === undefined
            ? yield* links.names.pipe(Effect.orElseSucceed(() => current ?? []))
            : [];
        if (current !== null && sameLinks(current, next)) return;
        const previous = current ?? [];
        current = next;
        for (const link of previous) {
          const kept = next.find((candidate) => candidate.environmentId === link.environmentId);
          if (kept?.label !== link.label) yield* FiberMap.remove(watchers, link.environmentId);
        }
        // Announced before any of a new link's machines, which a client would not place.
        yield* offer({ type: "links", links: next });
        for (const link of next) {
          if (!(yield* FiberMap.has(watchers, link.environmentId))) {
            yield* FiberMap.run(watchers, link.environmentId, watch(link, offer));
          }
        }
      });

      yield* sync();
      return yield* Effect.forever(
        Effect.sleep(LINKS_RECHECK_INTERVAL).pipe(Effect.andThen(sync())),
      );
    }),
  ).pipe(Stream.withSpan("PeerMachinesRelay.stream"));

  return PeerMachinesRelay.of({ stream });
});

export const layer = Layer.effect(PeerMachinesRelay, make);
