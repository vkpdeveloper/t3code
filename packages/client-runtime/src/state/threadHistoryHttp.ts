import type { ThreadId } from "@t3tools/contracts/baseSchemas";
import { EnvironmentHttpApi } from "@t3tools/contracts/environmentHttp";
import { OrchestrationV2ThreadHistoryPage } from "@t3tools/contracts/orchestrationV2";
import { expandRecordIdTable } from "@t3tools/contracts/orchestrationV2IdTable";
import { restoreHistoryPageBodies } from "@t3tools/shared/orchestrationV2DedupedBodies";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";
import type * as HttpClientResponse from "effect/http/HttpClientResponse";
import * as HttpApiClient from "effect/http-api/HttpApiClient";

import type { RemoteEnvironmentAuthorization } from "../authorization/service.ts";
import type { PreparedConnection } from "../connection/model.ts";
import { isJsonRecord, readHistoryPageRows } from "../platform/threadRowReader.ts";
import * as ManagedRelay from "../relay/managedRelay.ts";
import {
  executeAuthenticatedEnvironmentHttpRequest,
  withOrchestrationProtocolHeader,
} from "./environmentHttpAuth.ts";

// The deadline covers the body download, and a page of a long thread over a slow
// Tailscale or relay link can take far longer than the server needs to build it.
const DEFAULT_THREAD_HISTORY_TIMEOUT_MS = 60_000;

const decodePage = Schema.decodeUnknownEffect(OrchestrationV2ThreadHistoryPage);

/** Decodes like the endpoint's codec, which alone would hold a phone's only thread for too long. */
const decodeHistoryPage = Effect.fnUntraced(function* (body: unknown) {
  expandRecordIdTable(body, () => null);
  if (!isJsonRecord(body)) return yield* decodePage(body);
  const { rest, rows } = yield* readHistoryPageRows(body);
  return { ...(yield* decodePage(rest)), ...rows };
});

const decodeResponse = (response: HttpClientResponse.HttpClientResponse) =>
  response.status === 200
    ? Effect.flatMap(response.json, decodeHistoryPage)
    : HttpApiClient.decodeResponse(EnvironmentHttpApi, {
        group: "orchestration",
        endpoint: "threadHistoryPage",
      })(response);

export const fetchEnvironmentThreadHistoryPage = Effect.fn(
  "clientRuntime.state.fetchEnvironmentThreadHistoryPage",
)(function* (input: {
  readonly prepared: PreparedConnection;
  readonly threadId: ThreadId;
  readonly cursor: string;
  readonly throughEntryId?: string | undefined;
  readonly throughStart?: boolean | undefined;
  readonly view?: "work" | undefined;
  readonly detach?: boolean | undefined;
  readonly deferTurns?: boolean | undefined;
  readonly signer: Option.Option<ManagedRelay.ManagedRelayDpopSigner["Service"]>;
  readonly remoteAuthorization?: Option.Option<RemoteEnvironmentAuthorization["Service"]>;
  readonly timeoutMs?: number;
}) {
  const endpoint = {
    params: { threadId: input.threadId },
    query: {
      cursor: input.cursor,
      dedupeBodies: "1",
      compactIds: "1",
      compactItemBodies: "1",
      ...(input.view === undefined
        ? { deferWork: "1", ...(input.deferTurns === false ? {} : { deferTurns: "1" }) }
        : {}),
      ...(input.detach === true ? { detach: "1" } : {}),
      ...(input.view === undefined ? {} : { view: input.view }),
      ...(input.throughEntryId === undefined ? {} : { throughEntryId: input.throughEntryId }),
      ...(input.throughStart === true ? { throughStart: "1" as const } : {}),
    },
  };
  return yield* executeAuthenticatedEnvironmentHttpRequest({
    ...input,
    group: "orchestration",
    method: "GET",
    url: (urls) => urls.threadHistoryPage(endpoint),
    timeoutMs: input.timeoutMs ?? DEFAULT_THREAD_HISTORY_TIMEOUT_MS,
    request: ({ client, headers }) =>
      client
        .threadHistoryPage({
          ...endpoint,
          headers: withOrchestrationProtocolHeader(headers),
          responseMode: "response-only",
        })
        .pipe(Effect.flatMap(decodeResponse)),
  }).pipe(Effect.map(restoreHistoryPageBodies));
});
