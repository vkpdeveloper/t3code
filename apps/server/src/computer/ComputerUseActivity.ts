import { CommandId, type ThreadId } from "@t3tools/contracts";
import * as Context from "effect/Context";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FiberMap from "effect/FiberMap";
import * as Layer from "effect/Layer";
import * as PubSub from "effect/PubSub";
import type * as Scope from "effect/Scope";
import * as Stream from "effect/Stream";

import * as ServerEnvironment from "../environment/ServerEnvironment.ts";
import * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import * as DesktopBrowserChannel from "../preview/DesktopBrowserChannel.ts";
import * as PreviewAgentActivity from "../preview/PreviewAgentActivity.ts";

/** A thread whose last Computer Use call ended this long ago is done with it. */
const IDLE = Duration.seconds(15);

export interface ComputerUseInUse {
  readonly threadId: ThreadId;
  readonly app: string;
}

/**
 * Which threads are using Computer Use on which app, so the desktop app can show it in the menu
 * bar and stop it. A thread's entry ends `IDLE` after its last call, when its turn ends, or when
 * the person stops it there.
 */
export class ComputerUseActivity extends Context.Service<
  ComputerUseActivity,
  {
    /** Runs `use` with the thread shown as using `app`, until `IDLE` after its last call ends. */
    readonly inUse: <A, E, R>(
      threadId: ThreadId,
      app: string,
      use: Effect.Effect<A, E, R>,
    ) => Effect.Effect<A, E, R>;
    /** Ends the thread's entry now; false when it had none. */
    readonly end: (threadId: ThreadId) => Effect.Effect<boolean>;
    /** Every thread in use after each change, from subscription on. */
    readonly changes: Effect.Effect<
      PubSub.Subscription<ReadonlyArray<ComputerUseInUse>>,
      never,
      Scope.Scope
    >;
  }
>()("t3/computer/ComputerUseActivity") {}

const make = Effect.gen(function* () {
  const turns = yield* (yield* PreviewAgentActivity.PreviewAgentActivity).changes;
  const changes = yield* PubSub.unbounded<ReadonlyArray<ComputerUseInUse>>();
  const active = new Map<ThreadId, ComputerUseInUse>();
  const calls = new Map<ThreadId, number>();
  const expiries = yield* FiberMap.make<ThreadId>();

  const publish = Effect.suspend(() => PubSub.publish(changes, [...active.values()]));
  const drop = (threadId: ThreadId) =>
    Effect.suspend(() =>
      active.delete(threadId) ? publish.pipe(Effect.as(true)) : Effect.succeed(false),
    );

  const end = Effect.fn("ComputerUseActivity.end")(function* (threadId: ThreadId) {
    yield* FiberMap.remove(expiries, threadId);
    return yield* drop(threadId);
  });

  const begin = Effect.fn("ComputerUseActivity.begin")(function* (threadId: ThreadId, app: string) {
    calls.set(threadId, (calls.get(threadId) ?? 0) + 1);
    yield* FiberMap.remove(expiries, threadId);
    if (active.get(threadId)?.app === app) return;
    active.set(threadId, { threadId, app });
    yield* publish;
  });

  // A thread stopped or ended while its call ran stays gone when the call returns.
  const finish = (threadId: ThreadId) =>
    Effect.suspend(() => {
      const left = (calls.get(threadId) ?? 1) - 1;
      if (left > 0) {
        calls.set(threadId, left);
        return Effect.void;
      }
      calls.delete(threadId);
      if (!active.has(threadId)) return Effect.void;
      return FiberMap.run(
        expiries,
        threadId,
        Effect.sleep(IDLE).pipe(Effect.andThen(drop(threadId))),
      ).pipe(Effect.asVoid);
    });

  const inUse = Effect.fn("ComputerUseActivity.inUse")(function* <A, E, R>(
    threadId: ThreadId,
    app: string,
    use: Effect.Effect<A, E, R>,
  ) {
    return yield* Effect.acquireUseRelease(
      begin(threadId, app),
      () => use,
      () => finish(threadId),
    );
  });

  yield* Stream.fromSubscription(turns).pipe(
    Stream.filter((change) => !change.active),
    Stream.runForEach((change) => end(change.threadId)),
    Effect.forkScoped,
  );

  return ComputerUseActivity.of({ inUse, end, changes: PubSub.subscribe(changes) });
});

export const layer = Layer.effect(ComputerUseActivity, make);

/**
 * Tells the desktop app that started this server which threads use Computer Use, with their
 * titles, and stops a thread the person stops from its menu-bar item.
 */
export const layerDesktopMenuBar = Layer.effectDiscard(
  Effect.gen(function* () {
    const channel = yield* DesktopBrowserChannel.DesktopBrowserChannel;
    if (!channel.available) return;
    const activity = yield* ComputerUseActivity;
    const threads = yield* ThreadManagementService.ThreadManagementService;
    const random = yield* SecureRandom.SecureRandom;
    const environmentId = yield* (yield* ServerEnvironment.ServerEnvironment).getEnvironmentId;
    const titles = new Map<ThreadId, string>();

    yield* Stream.fromSubscription(yield* activity.changes).pipe(
      Stream.runForEach((inUse) =>
        Effect.gen(function* () {
          const missing = inUse.filter((entry) => !titles.has(entry.threadId));
          if (missing.length > 0) {
            const found = yield* threads
              .getThreadTitles(missing.map((entry) => entry.threadId))
              .pipe(Effect.orElseSucceed((): Record<ThreadId, string> => ({})));
            for (const { threadId } of missing) titles.set(threadId, found[threadId] ?? "");
          }
          for (const threadId of titles.keys()) {
            if (!inUse.some((entry) => entry.threadId === threadId)) titles.delete(threadId);
          }
          yield* channel.computerUse(
            environmentId,
            inUse.map((entry) => ({ ...entry, threadTitle: titles.get(entry.threadId) ?? "" })),
          );
        }),
      ),
      Effect.forkScoped,
    );

    yield* channel.computerUseStops.pipe(
      Stream.runForEach((threadId) =>
        Effect.gen(function* () {
          // The menu-bar item stops only a thread it shows.
          if (!(yield* activity.end(threadId))) return;
          const id = yield* random.uuidV4().pipe(Effect.orDie);
          yield* threads
            .dispatch({
              type: "thread.stop",
              commandId: CommandId.make(`computer-use:stop:${threadId}:${id}`),
              threadId,
            })
            .pipe(
              Effect.catch((error) =>
                Effect.logWarning("Could not stop a thread from the Computer Use menu-bar item", {
                  threadId,
                  error,
                }),
              ),
            );
        }),
      ),
      Effect.forkScoped,
    );
  }),
);
