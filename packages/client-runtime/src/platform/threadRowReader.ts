import {
  OrchestrationV2ProjectedTurnItemJson,
  OrchestrationV2ThreadProjection,
  OrchestrationV2ThreadProjectionJson,
  OrchestrationV2TurnItemJson,
} from "@t3tools/contracts/orchestrationV2";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

import { makeJsonRowReader } from "./jsonRowReader.ts";

/** A row the reader does not recognize goes through the table's codec alone, not with the rest. */
function makeTableReader<Row>(
  table: Schema.Codec<ReadonlyArray<Row>, unknown>,
  read: (row: unknown) => Row | undefined,
) {
  const decode = Schema.decodeUnknownEffect(Schema.toCodecJson(table));
  return Effect.fnUntraced(function* (rows: unknown) {
    if (!Array.isArray(rows)) return yield* decode(rows);
    const decoded: Array<Row> = [];
    for (const row of rows) {
      const known = read(row);
      if (known === undefined) decoded.push(...(yield* decode([row])));
      else decoded.push(known);
    }
    return decoded;
  });
}

const { attempts, nodes, providerTurns, messages, checkpoints, turnItems, visibleTurnItems } =
  OrchestrationV2ThreadProjection.fields;
const json = OrchestrationV2ThreadProjectionJson.fields;
const readAttempts = makeTableReader(attempts, makeJsonRowReader(json.attempts.value));
const readNodes = makeTableReader(nodes, makeJsonRowReader(json.nodes.value));
const readProviderTurns = makeTableReader(
  providerTurns,
  makeJsonRowReader(json.providerTurns.value),
);
const readMessages = makeTableReader(messages, makeJsonRowReader(json.messages.value));
const readCheckpoints = makeTableReader(checkpoints, makeJsonRowReader(json.checkpoints.value));
const readTurnItems = makeTableReader(turnItems, makeJsonRowReader(OrchestrationV2TurnItemJson));
const readVisibleTurnItems = makeTableReader(
  visibleTurnItems,
  makeJsonRowReader(OrchestrationV2ProjectedTurnItemJson),
);

type JsonRecord = Readonly<Record<string, unknown>>;

export const isJsonRecord = (value: unknown): value is JsonRecord =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const NO_ROWS = {
  attempts: [],
  nodes: [],
  providerTurns: [],
  messages: [],
  checkpoints: [],
  turnItems: [],
  visibleTurnItems: [],
};

/**
 * Rows are most of a thread, and the codec visits every field of each. This decodes the tables
 * that grow with a thread mostly without it. `rest` is what the codec still has to decode.
 */
export const readProjectionRows = Effect.fnUntraced(function* (projection: JsonRecord) {
  return {
    rest: { ...projection, ...NO_ROWS },
    rows: {
      attempts: yield* readAttempts(projection.attempts),
      nodes: yield* readNodes(projection.nodes),
      providerTurns: yield* readProviderTurns(projection.providerTurns),
      messages: yield* readMessages(projection.messages),
      checkpoints: yield* readCheckpoints(projection.checkpoints),
      turnItems: yield* readTurnItems(projection.turnItems),
      visibleTurnItems: yield* readVisibleTurnItems(projection.visibleTurnItems),
    },
  };
});

/** Like `readProjectionRows`, for a page of older history. */
export const readHistoryPageRows = Effect.fnUntraced(function* (page: JsonRecord) {
  return {
    rest: { ...page, items: [], ...(page.messages === undefined ? {} : { messages: [] }) },
    rows: {
      items: yield* readVisibleTurnItems(page.items),
      ...(page.messages === undefined ? {} : { messages: yield* readMessages(page.messages) }),
    },
  };
});
