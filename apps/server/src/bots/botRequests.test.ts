import { expect, it } from "@effect/vitest";
import { BotId, RuntimeRequestId, ThreadId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import type { OrchestrationV2ServerCommand } from "@t3tools/contracts/orchestrationV2";
import type { SecretRequestAnswerInput } from "@t3tools/contracts/secretRequest";
import * as Effect from "effect/Effect";

import { makeBotRequests } from "./botRequests.ts";

const SECRET_VALUE = "hunter2-app-store-password";
const watched = ThreadId.make("thread-watched");
const unwatched = ThreadId.make("thread-other");
const cardId = TurnItemId.make("item-secret");
const approvalId = RuntimeRequestId.make("request-approval");

// Its list holds only the newest sessions; watches are looked up in the store.
const bot = { id: BotId.make("bot-1"), sessions: [] } as unknown as Bot;
const stored = new Map([
  [watched, { threadId: watched, watching: true }],
  [unwatched, { threadId: unwatched, watching: false }],
]);

function setup() {
  const logged: Array<string> = [];
  const dispatched: Array<OrchestrationV2ServerCommand> = [];
  const answered: Array<SecretRequestAnswerInput> = [];
  const requests = makeBotRequests({
    store: {
      logAction: (_botId: unknown, text: string) => Effect.sync(() => logged.push(text)),
      getSession: (_botId: unknown, threadId: ThreadId) =>
        Effect.succeed(stored.get(threadId) ?? null),
      touchWatch: () => Effect.void,
    },
    threads: {
      getThreadShell: (threadId: ThreadId) =>
        Effect.succeed({
          id: threadId,
          title: "Deploy",
          deletedAt: null,
          pendingRuntimeRequest: null,
        }),
      getThreadRecords: () =>
        Effect.succeed({
          runtimeRequests: [{ id: approvalId, kind: "command", status: "pending" }],
          turnItems: [
            {
              id: cardId,
              type: "secret_request",
              label: "App Store password",
              secretStatus: "pending",
              ordinal: 1,
            },
            {
              id: TurnItemId.make("item-approval"),
              type: "approval_request",
              requestId: approvalId,
              title: "Run fastlane",
            },
          ],
        }),
      dispatch: (command: OrchestrationV2ServerCommand) =>
        Effect.sync(() => dispatched.push(command)),
    },
    secrets: { env: () => Effect.succeed({ APPLE_PASSWORD: SECRET_VALUE }) },
    secretRequests: {
      answer: (input: SecretRequestAnswerInput) => Effect.sync(() => answered.push(input)),
    },
  } as never);
  return { requests, logged, dispatched, answered };
}

it.effect("acts only in watched sessions and only with secrets it has", () =>
  Effect.gen(function* () {
    const { requests, logged, dispatched, answered } = setup();
    const refusals = yield* Effect.all([
      requests.answerRequest({ bot, threadId: unwatched, decision: "approve" }).pipe(Effect.flip),
      requests.giveSecret({ bot, threadId: unwatched, secret: "APPLE_PASSWORD" }).pipe(Effect.flip),
      requests.giveSecret({ bot, threadId: watched, secret: "MISSING" }).pipe(Effect.flip),
    ]);
    expect(refusals.map((error) => error.message)).toEqual([
      "You can only answer in a session you watch. Tell the user what it needs instead.",
      "You can only answer in a session you watch. Tell the user what it needs instead.",
      "You have no secret named MISSING. `bot_secret_names` lists yours.",
    ]);
    expect({ logged, dispatched, answered }).toEqual({ logged: [], dispatched: [], answered: [] });
  }),
);

it.effect("approves through the client's respond command and logs it", () =>
  Effect.gen(function* () {
    const { requests, logged, dispatched } = setup();
    yield* requests.answerRequest({
      bot,
      threadId: watched,
      requestId: approvalId,
      decision: "approve_for_session",
    });
    expect(dispatched).toMatchObject([
      { type: "runtime-request.respond", requestId: approvalId, decision: "acceptForSession" },
    ]);
    expect(logged).toEqual([`Approved "Run fastlane" for the rest of the session "Deploy".`]);
  }),
);

it.effect("gives a secret to the card without returning or logging its value", () =>
  Effect.gen(function* () {
    const { requests, logged, answered } = setup();
    const result = yield* requests.giveSecret({
      bot,
      threadId: watched,
      secret: "APPLE_PASSWORD",
    });
    expect(answered).toEqual([
      {
        threadId: watched,
        turnItemId: cardId,
        answer: { type: "save", secret: SECRET_VALUE },
      },
    ]);
    expect(logged).toEqual([`Gave APPLE_PASSWORD to "Deploy".`]);
    expect(JSON.stringify([result, logged])).not.toContain(SECRET_VALUE);
  }),
);
