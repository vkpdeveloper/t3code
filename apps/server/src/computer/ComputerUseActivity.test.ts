import { expect, it } from "@effect/vitest";
import { ThreadId } from "@t3tools/contracts";
import * as Deferred from "effect/Deferred";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Layer from "effect/Layer";
import * as PubSub from "effect/PubSub";
import * as TestClock from "effect/testing/TestClock";

import * as PreviewAgentActivity from "../preview/PreviewAgentActivity.ts";
import * as ComputerUseActivity from "./ComputerUseActivity.ts";

const design = ThreadId.make("thread-design");
const notes = ThreadId.make("thread-notes");

const layer = ComputerUseActivity.layer.pipe(Layer.provideMerge(PreviewAgentActivity.layer));

it.effect("ends a thread's Computer Use 15 seconds after its last call or when its turn ends", () =>
  Effect.gen(function* () {
    const activity = yield* ComputerUseActivity.ComputerUseActivity;
    const turns = yield* PreviewAgentActivity.PreviewAgentActivity;
    const changes = yield* activity.changes;
    const next = PubSub.take(changes).pipe(
      Effect.map((inUse) => inUse.map((entry) => `${entry.threadId} ${entry.app}`)),
    );

    const slowCall = Effect.fnUntraced(function* (threadId: ThreadId, app: string) {
      const release = yield* Deferred.make<void>();
      const call = yield* activity
        .inUse(threadId, app, Deferred.await(release))
        .pipe(Effect.forkChild({ startImmediately: true }));
      return Deferred.succeed(release, undefined).pipe(Effect.andThen(Fiber.join(call)));
    });

    yield* activity.inUse(design, "Figma", Effect.void);
    expect(yield* next).toEqual(["thread-design Figma"]);
    yield* TestClock.adjust("14 seconds");
    const returnDesign = yield* slowCall(design, "Figma");
    yield* TestClock.adjust("1 minute");
    expect(yield* PubSub.remaining(changes)).toBe(0);
    yield* returnDesign;
    yield* TestClock.adjust("14 seconds");
    expect(yield* PubSub.remaining(changes)).toBe(0);
    yield* TestClock.adjust("1 second");
    expect(yield* next).toEqual([]);

    // A turn that ends while its call runs stays gone when the call returns.
    const endTurn = yield* turns.begin(notes);
    const returnNotes = yield* slowCall(notes, "Notes");
    expect(yield* next).toEqual(["thread-notes Notes"]);
    yield* endTurn;
    expect(yield* next).toEqual([]);
    yield* returnNotes;
    yield* TestClock.adjust("15 seconds");
    expect(yield* PubSub.remaining(changes)).toBe(0);
  }).pipe(Effect.provide(layer)),
);

it.effect("ends only a thread that is using Computer Use", () =>
  Effect.gen(function* () {
    const activity = yield* ComputerUseActivity.ComputerUseActivity;
    yield* activity.inUse(design, "Figma", Effect.void);

    expect(yield* activity.end(notes)).toBe(false);
    expect(yield* activity.end(design)).toBe(true);
    expect(yield* activity.end(design)).toBe(false);
  }).pipe(Effect.provide(layer)),
);
