import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Queue from "effect/Queue";
import * as Ref from "effect/Ref";
import * as TestClock from "effect/testing/TestClock";

import * as BotStore from "../bots/BotStore.ts";
import * as ServerConfig from "../config.ts";
import * as SqlitePersistence from "../persistence/Sqlite.ts";
import { makeLinkedWakeDelivery } from "./linkedWakeDelivery.ts";

const layer = BotStore.layer.pipe(
  Layer.provideMerge(
    Layer.mergeAll(
      SqlitePersistence.layerMemory,
      ServerConfig.layerTest(process.cwd(), { prefix: "linked-wake-delivery-test-" }),
    ),
  ),
  Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
);

const laptop = EnvironmentId.make("environment-laptop");
const box = EnvironmentId.make("environment-box");
const threadId = ThreadId.make("thread-watched");
const wake = (text: string) =>
  ({ _tag: "wake", botName: "Goldie", threadId, title: "Fix the build", text }) as const;

/** A store whose removals (each a wake the machine took, or dropped) can be awaited. */
const startDelivery = Effect.fn(function* (online: Ref.Ref<ReadonlySet<EnvironmentId>>) {
  const store = yield* BotStore.BotStore;
  const removed = yield* Queue.unbounded<ReadonlyArray<string>>();
  const sent = yield* Queue.unbounded<{
    environmentId: EnvironmentId;
    id: string;
    text: string;
    ok: boolean;
  }>();
  const delivery = yield* makeLinkedWakeDelivery({
    store: {
      ...store,
      removeLinkedDeliveries: (ids) =>
        store.removeLinkedDeliveries(ids).pipe(Effect.tap(() => Queue.offer(removed, ids))),
    },
    state: () => Effect.succeed("ready"),
    send: (environmentId, { id, text }) =>
      Effect.gen(function* () {
        const ok = (yield* Ref.get(online)).has(environmentId);
        yield* Queue.offer(sent, { environmentId, id, text, ok });
        if (!ok)
          return yield* new OrchestratorMcpFailure({
            code: "orchestration_error",
            message: "It may be offline or asleep.",
          });
      }),
    isFinal: (error) => error.code === "invalid_request",
  });
  return { store, removed, sent, delivery };
});

it.effect(
  "a wake left by a restart waits for its offline machine, never holding back another, and goes once with the same id",
  () =>
    Effect.gen(function* () {
      const online = yield* Ref.make<ReadonlySet<EnvironmentId>>(new Set([box]));
      const store = yield* BotStore.BotStore;
      const toLaptop = yield* store.addLinkedDelivery(laptop, wake("The run failed."));
      const toBox = yield* store.addLinkedDelivery(box, wake("It needs your OK."));

      const { removed, sent, delivery } = yield* startDelivery(online);
      const first = [yield* Queue.take(sent), yield* Queue.take(sent)];
      expect(first.map((attempt) => [attempt.id, attempt.ok]).toSorted()).toEqual(
        [
          [toBox, true],
          [toLaptop, false],
        ].toSorted(),
      );
      expect(yield* Queue.take(removed)).toEqual([toBox]);

      yield* Ref.set(online, new Set([box, laptop]));
      yield* delivery.reached(laptop);
      const retried = yield* Queue.take(sent);
      expect([retried.id, retried.ok]).toEqual([toLaptop, true]);
      expect(yield* Queue.take(removed)).toEqual([toLaptop]);
      expect(yield* store.listLinkedDeliveries()).toEqual([]);
    }).pipe(Effect.provide(layer)),
);

it.effect("wakes a machine did not take for a day become one note for its bot", () =>
  Effect.gen(function* () {
    const store = yield* BotStore.BotStore;
    yield* store.addLinkedDelivery(laptop, wake("The run failed."));
    yield* store.addLinkedDelivery(laptop, wake("It needs your OK."));
    yield* TestClock.adjust("25 hours");

    const online = yield* Ref.make<ReadonlySet<EnvironmentId>>(new Set([laptop]));
    const { removed, sent } = yield* startDelivery(online);
    expect(yield* Queue.take(removed)).toEqual([`wake-expired:${laptop}:Goldie:${threadId}`]);
    expect((yield* Queue.takeAll(sent)).map((attempt) => attempt.text)).toEqual([
      'Updates about "Fix the build" could not reach you for a day, so they were dropped. Read that thread if it still matters.',
    ]);
    expect(yield* store.listLinkedDeliveries()).toEqual([]);
  }).pipe(Effect.provide(layer)),
);
