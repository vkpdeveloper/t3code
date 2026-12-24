import { MachinesStreamEvent } from "@t3tools/contracts/machineAgent";
import { PEER_LINK_MACHINES_STREAM_ROUTE } from "@t3tools/contracts/peerLink";
import * as HttpRouter from "effect/http/HttpRouter";
import * as HttpServerResponse from "effect/http/HttpServerResponse";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import * as Stream from "effect/Stream";

import { eventStreamResponse } from "../eventStreamResponse.ts";
import * as MachineAgents from "../machineAgent/MachineAgents.ts";
import { admitLinkSession, withLinkExpiry } from "./linkAdmission.ts";

const encodeEvent = Schema.encodeEffect(
  Schema.fromJsonString(Schema.toCodecJson(MachinesStreamEvent)),
);

/**
 * This environment's own machine cards, as its clients see them, for the environments linked to
 * it. Only its own: what it relays from its links is never served on, so a link is one hop.
 */
export const layer = HttpRouter.add(
  "GET",
  PEER_LINK_MACHINES_STREAM_ROUTE,
  Effect.gen(function* () {
    const admitted = yield* admitLinkSession;
    if (HttpServerResponse.isHttpServerResponse(admitted)) return admitted;
    const machineAgents = yield* MachineAgents.MachineAgents;
    return withLinkExpiry(
      eventStreamResponse(
        machineAgents.stream.pipe(Stream.interruptWhen(admitted.revoked)),
        encodeEvent,
      ),
      admitted.linkExpiresAt,
    );
  }),
);
