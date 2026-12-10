import * as DateTime from "effect/DateTime";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as Schedule from "effect/Schedule";
import { HttpServerRequest, HttpServerResponse } from "effect/http";

import * as EnvironmentAuth from "../auth/EnvironmentAuth.ts";
import * as McpInvocationContext from "../mcp/McpInvocationContext.ts";
import * as ServerSettings from "../serverSettings.ts";

/** How soon an open stream ends after its link is revoked here or the beta is turned off. */
const ACCESS_RECHECK_INTERVAL = Duration.seconds(30);
export const NO_STORE = { "cache-control": "no-store" };

export const refusal = (status: number, error: string) =>
  HttpServerResponse.jsonUnsafe({ error }, { status, headers: NO_STORE });

/**
 * Admits a peer link's session, as `/mcp` does: no browser origin, the link's own bearer, and the
 * Linked environments beta on here. Every access level may read, as each reads through `/mcp`.
 */
export const admitLinkSession = Effect.gen(function* () {
  const request = yield* HttpServerRequest.HttpServerRequest;
  if (request.headers.origin !== undefined) return refusal(403, "origin_not_allowed");
  const auth = yield* EnvironmentAuth.EnvironmentAuth;
  const settings = yield* ServerSettings.ServerSettingsService;
  const linksEnabled = settings.getSettings.pipe(
    Effect.map((current) => current.linkedEnvironmentsEnabled),
    Effect.orElseSucceed(() => false),
  );
  // Verifying renews the link's session, as each `/mcp` call does.
  const verify = auth.authenticateMcpClient(request).pipe(Effect.option);
  const client = yield* verify;
  if (client._tag === "None") return refusal(401, "unauthorized");
  if (!client.value.peerLink) return refusal(403, "not_a_link_session");
  if (!(yield* linksEnabled)) return refusal(403, "linked_environments_off");
  return {
    params: new URLSearchParams(request.url.split("?", 2)[1] ?? ""),
    linkExpiresAt: client.value.linkExpiresAt,
    /** Completes once the link's session or the beta no longer admits it. */
    revoked: Effect.all([verify, linksEnabled]).pipe(
      Effect.repeat({
        schedule: Schedule.spaced(ACCESS_RECHECK_INTERVAL),
        until: ([current, enabled]) => current._tag === "None" || !enabled,
      }),
    ),
  };
});

export const withLinkExpiry = (
  response: HttpServerResponse.HttpServerResponse,
  linkExpiresAt: DateTime.Utc | undefined,
) =>
  linkExpiresAt === undefined
    ? response
    : HttpServerResponse.setHeader(
        response,
        McpInvocationContext.LINK_EXPIRES_AT_HEADER,
        DateTime.formatIso(linkExpiresAt),
      );
