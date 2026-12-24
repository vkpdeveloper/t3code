import * as NodeHttpServer from "@effect/platform-node/NodeHttpServer";
import type { LinkedMachinesStreamEvent, MachineCard } from "@t3tools/contracts/machineAgent";
import { PEER_LINK_MACHINES_STREAM_ROUTE } from "@t3tools/contracts/peerLink";
import * as TestClock from "effect/testing/TestClock";
import { expect, it } from "@effect/vitest";
import * as Context from "effect/Context";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Layer from "effect/Layer";
import * as Queue from "effect/Queue";
import * as Ref from "effect/Ref";
import * as Stream from "effect/Stream";
import * as FetchHttpClient from "effect/http/FetchHttpClient";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";

import * as MachineAgents from "../machineAgent/MachineAgents.ts";
import * as LinkMachinesHttp from "./linkMachinesHttp.ts";
import * as PeerLinks from "./PeerLinks.ts";
import { descriptorOf, layerLinkingEnvironment, linkTo, servePeer } from "./PeerLinks.testkit.ts";
import * as PeerMachinesRelay from "./PeerMachinesRelay.ts";

const laptop = descriptorOf("environment-laptop", "Laptop");
const box = descriptorOf("environment-box", "Box", { linkMachinesStream: true });

const boxCard: MachineCard = {
  id: "local",
  kind: "local",
  label: "box",
  hostname: "box",
  status: "online",
  error: null,
  agentVersion: null,
  osName: null,
  kernel: null,
  t3Version: null,
  snapshot: null,
  slow: null,
  pressure: null,
  threads: [],
  latencyMs: null,
  tailscale: null,
};

/** B, serving its machines to its links; `closed` completes each time a reader's stream ends. */
const serveBox = Effect.gen(function* () {
  const closed = yield* Queue.unbounded<void>();
  const machines = Layer.mock(MachineAgents.MachineAgents)({
    stream: Stream.make({ type: "cards" as const, cards: [boxCard], history: {} }).pipe(
      Stream.concat(Stream.never),
      Stream.ensuring(Queue.offer(closed, undefined)),
    ),
  });
  const peer = yield* servePeer(box, Layer.empty, LinkMachinesHttp.layer).pipe(
    Effect.provide(machines),
  );
  return { ...peer, closed };
});

/** A, holding the link and relaying B's machines to its own clients. */
const makeLaptop = Effect.gen(function* () {
  const linking = yield* layerLinkingEnvironment(laptop).pipe(Layer.build);
  const relay = yield* PeerMachinesRelay.layer.pipe(
    Layer.provide(Layer.succeedContext(linking)),
    Layer.provide(FetchHttpClient.layer),
    Layer.build,
  );
  return {
    links: Context.get(linking, PeerLinks.PeerLinks),
    relay: Context.get(relay, PeerMachinesRelay.PeerMachinesRelay),
  };
});

const listen = (relay: PeerMachinesRelay.PeerMachinesRelay["Service"]) =>
  Effect.gen(function* () {
    const received = yield* Queue.unbounded<LinkedMachinesStreamEvent>();
    const fiber = yield* relay.stream.pipe(
      Stream.runForEach((event) => Queue.offer(received, event)),
      Effect.forkScoped,
    );
    return { received, fiber };
  });

it.effect("relays a link's machines tagged with its environment, and stops with the client", () =>
  Effect.scoped(
    Effect.gen(function* () {
      const b = yield* serveBox;
      const a = yield* makeLaptop;
      yield* linkTo(a.links, b, "read-only");

      const { received, fiber } = yield* listen(a.relay);
      expect(yield* Queue.take(received)).toEqual({
        type: "links",
        links: [{ environmentId: box.environmentId, label: "Box" }],
      });
      expect(yield* Queue.take(received)).toMatchObject({
        type: "machines",
        environmentId: box.environmentId,
        event: { type: "cards", cards: [{ id: "local", hostname: "box" }] },
      });

      // The client unsubscribing ends B's stream too, so its connections can stop.
      yield* Fiber.interrupt(fiber);
      yield* Queue.take(b.closed);
    }),
  ).pipe(Effect.provide(NodeHttpServer.layerTest)),
);

it.effect("reports a link that refuses and keeps relaying once it answers again", () =>
  Effect.scoped(
    Effect.gen(function* () {
      const b = yield* serveBox;
      const a = yield* makeLaptop;
      yield* linkTo(a.links, b);
      yield* Ref.set(b.descriptor, descriptorOf("environment-box", "Box"));

      const { received } = yield* listen(a.relay);
      expect((yield* Queue.take(received)).type).toBe("links");
      expect(yield* Queue.take(received)).toEqual({
        type: "unreachable",
        environmentId: box.environmentId,
        message:
          "Box runs a T3 Code version that does not share its machines over a link. Update it to see its machines from here.",
      });

      yield* Ref.set(b.descriptor, box);
      yield* TestClock.adjust(Duration.seconds(5));
      expect(yield* Queue.take(received)).toMatchObject({
        type: "machines",
        environmentId: box.environmentId,
        event: { type: "cards" },
      });
    }),
  ).pipe(Effect.provide(NodeHttpServer.layerTest)),
);

it.effect("serves machines only to a link's own session", () =>
  Effect.scoped(
    Effect.gen(function* () {
      const b = yield* serveBox;
      const a = yield* makeLaptop;
      yield* linkTo(a.links, b);
      const linkBearer = `Bearer ${(yield* a.links.resolve(box.environmentId)).token}`;
      const agent = yield* b.auth.issueMcpClientSession({
        label: "ChatGPT",
        access: "full-access",
        peerLink: false,
        client: { deviceType: "bot" },
      });
      const http = yield* HttpClient.HttpClient;
      const statusOf = (headers: Record<string, string>) =>
        http
          .execute(
            HttpClientRequest.get(`${b.url}${PEER_LINK_MACHINES_STREAM_ROUTE}`).pipe(
              HttpClientRequest.setHeaders(headers),
            ),
          )
          .pipe(Effect.map((response) => response.status));

      expect(yield* statusOf({})).toBe(401);
      expect(yield* statusOf({ authorization: `Bearer ${agent.token}` })).toBe(403);
      expect(yield* statusOf({ authorization: linkBearer, origin: "https://app.t3.codes" })).toBe(
        403,
      );
    }),
  ).pipe(Effect.provide(Layer.merge(NodeHttpServer.layerTest, FetchHttpClient.layer))),
);
