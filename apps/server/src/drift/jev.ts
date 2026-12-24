import * as Effect from "effect/Effect";
import * as Redacted from "effect/Redacted";
import * as Schema from "effect/Schema";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";
import * as HttpClientResponse from "effect/http/HttpClientResponse";

/**
 * TypeSafe's Jev on OpenRouter's Decisions API: a fast model that answers bounded questions. It
 * classifies, it never acts, so Drift asks it about each utterance while the agent already works.
 * Measured at about 270 ms a decision from a server in us-east.
 */
const JEV_MODEL = "typesafe/jev-1.14";
const DECISIONS_URL = "https://openrouter.ai/api/v1/decisions";
const JEV_TIMEOUT = "3 seconds";

export type DriftRoute = "drift" | "stop" | "other";

const ROUTE_QUESTION = {
  instructions:
    "The user turned on Drift, a voice assistant that acts on their computer, and said this. Is it a request for Drift, a request to stop what Drift is doing, or speech not meant for Drift, such as talking to someone else?",
  type: "choice",
  criteria: {
    drift: "a request for Drift",
    stop: "stop what Drift is doing",
    other: "not meant for Drift",
  },
} as const;

const encodeEvidence = Schema.encodeEffect(
  Schema.fromJsonString(
    Schema.Struct({ text: Schema.String, context: Schema.Struct({ drift: Schema.String }) }),
  ),
);

const JevReply = Schema.Struct({
  answers: Schema.Struct({
    route: Schema.Struct({ choice: Schema.Literals(["drift", "stop", "other"]) }),
  }),
});

/** What the utterance is for, or null when Jev could not say. Drift then treats it as a request. */
export const askJev = Effect.fn("Drift.askJev")(
  function* (
    http: HttpClient.HttpClient,
    key: Redacted.Redacted<string>,
    text: string,
    working: boolean,
  ) {
    const evidence = yield* encodeEvidence({
      text,
      context: { drift: working ? "working" : "waiting" },
    });
    const request = HttpClientRequest.post(DECISIONS_URL).pipe(
      HttpClientRequest.bearerToken(key),
      HttpClientRequest.bodyJsonUnsafe({
        model: JEV_MODEL,
        state: [evidence],
        questions: { route: ROUTE_QUESTION },
      }),
    );
    const response = yield* http.execute(request);
    if (response.status < 200 || response.status >= 300) return null;
    const reply = yield* HttpClientResponse.schemaBodyJson(JevReply)(response);
    return reply.answers.route.choice satisfies DriftRoute;
  },
  (effect) =>
    effect.pipe(
      Effect.timeoutOption(JEV_TIMEOUT),
      Effect.map((answer) => (answer._tag === "Some" ? answer.value : null)),
      Effect.orElseSucceed(() => null),
    ),
);
