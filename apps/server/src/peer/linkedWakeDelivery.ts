import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as DateTime from "effect/DateTime";
import * as Deferred from "effect/Deferred";
import * as Duration from "effect/Duration";
import * as Effect from "effect/Effect";
import * as FiberMap from "effect/FiberMap";

import type * as BotStore from "../bots/BotStore.ts";
import type { LinkedDelivery, StoredLinkedDelivery } from "../bots/botThreadNotesStore.ts";

/** A wake a machine has not taken by now is dropped, and its bot told so once it is back. */
const WAKE_EXPIRES_AFTER = Duration.days(1);
const RETRY_MIN = Duration.seconds(10);
// Long enough not to hammer a machine that is off; a sign of it coming back retries sooner.
const RETRY_MAX = Duration.minutes(15);

type Wake = Extract<LinkedDelivery, { readonly _tag: "wake" }>;

/** Whether wakes can go to a machine now: yes, not while links are off here, or never again. */
export type LinkedMachineState = "ready" | "off" | "unlinked";

const expiredNote = (wake: Wake): Wake => ({
  _tag: "wake",
  botName: wake.botName,
  threadId: wake.threadId,
  title: wake.title,
  text: `Updates about "${wake.title}" could not reach you for a day, so they were dropped. Read that thread if it still matters.`,
  expired: true,
});

/**
 * One per machine: `wait` resolves on the next `fire`, or at once for a fire nobody waited for,
 * so a wake queued while that machine's fiber was busy is not left waiting.
 */
const makeSignal = () => {
  const waiting = new Map<EnvironmentId, Deferred.Deferred<void>>();
  const missed = new Set<EnvironmentId>();
  return {
    fire: (environmentId: EnvironmentId) =>
      Effect.suspend(() => {
        const deferred = waiting.get(environmentId);
        if (deferred === undefined) {
          missed.add(environmentId);
          return Effect.void;
        }
        waiting.delete(environmentId);
        return Deferred.succeed(deferred, undefined);
      }),
    wait: Effect.fnUntraced(function* (environmentId: EnvironmentId) {
      if (missed.delete(environmentId)) return;
      const deferred = waiting.get(environmentId) ?? (yield* Deferred.make<void>());
      waiting.set(environmentId, deferred);
      yield* Deferred.await(deferred);
    }),
  };
};

/**
 * Delivers the wakes queued in the store for linked machines' bots: each machine on its own
 * fiber, in order, a wake removed only once that machine confirms it. A machine that does not
 * answer is tried again with a backoff, or as soon as it shows signs of life (`reached`).
 */
export const makeLinkedWakeDelivery = Effect.fn("LinkedWakeDelivery.make")(function* (deps: {
  readonly store: Pick<
    BotStore.BotStore["Service"],
    "listLinkedDeliveries" | "removeLinkedDeliveries" | "expireLinkedWakes"
  >;
  readonly state: (environmentId: EnvironmentId) => Effect.Effect<LinkedMachineState>;
  /** Tells the machine's bot; `id` stays the same across retries so it takes the wake once. */
  readonly send: (
    environmentId: EnvironmentId,
    wake: { readonly id: string; readonly botName: string; readonly text: string },
  ) => Effect.Effect<void, OrchestratorMcpFailure>;
  /** A refusal there, which retrying cannot change. */
  readonly isFinal: (error: OrchestratorMcpFailure) => boolean;
}) {
  const fibers = yield* FiberMap.make<EnvironmentId>();
  const queuedSignal = makeSignal();
  const reachedSignal = makeSignal();

  const wakesFor = (environmentId: EnvironmentId) =>
    deps.store
      .listLinkedDeliveries(environmentId)
      .pipe(
        Effect.map((entries) =>
          entries.flatMap((entry) =>
            entry.delivery._tag === "wake" ? [{ ...entry, wake: entry.delivery }] : [],
          ),
        ),
      );

  const expireStale = Effect.fn("LinkedWakeDelivery.expireStale")(function* (
    wakes: ReadonlyArray<StoredLinkedDelivery & { readonly wake: Wake }>,
  ) {
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const stale = wakes.filter(
      (entry) =>
        entry.wake.expired !== true &&
        nowMs - entry.createdAtMs >= Duration.toMillis(WAKE_EXPIRES_AFTER),
    );
    if (stale.length === 0) return false;
    const notes = new Map(
      stale.map((entry) => [
        `wake-expired:${entry.environmentId}:${entry.wake.botName}:${entry.wake.threadId}`,
        expiredNote(entry.wake),
      ]),
    );
    yield* deps.store.expireLinkedWakes(
      stale,
      Array.from(notes, ([key, delivery]) => ({ key, delivery })),
    );
    yield* Effect.logWarning("Dropped wakes a linked machine did not take for a day", {
      environmentId: stale[0]?.environmentId,
      count: stale.length,
    });
    return true;
  });

  /** Nothing can reach a machine that is no longer linked: what it was owed goes. */
  const dropUnlinked = Effect.fn("LinkedWakeDelivery.dropUnlinked")(function* (
    environmentId: EnvironmentId,
  ) {
    const wakes = yield* wakesFor(environmentId);
    yield* deps.store.removeLinkedDeliveries(wakes.map((entry) => entry.id));
    yield* Effect.logWarning("Dropped wakes for a machine that is no longer linked", {
      environmentId,
      count: wakes.length,
    });
    return "idle" as const;
  });

  /** Delivers what the machine is owed, in order; "retry" when it stopped at one it did not take. */
  const deliverAll = Effect.fn("LinkedWakeDelivery.deliverAll")(function* (
    environmentId: EnvironmentId,
  ) {
    let wakes = yield* wakesFor(environmentId);
    if (yield* expireStale(wakes)) wakes = yield* wakesFor(environmentId);
    if (wakes.length === 0) return "idle" as const;
    const state = yield* deps.state(environmentId);
    if (state === "off") return "retry" as const;
    if (state === "unlinked") return yield* dropUnlinked(environmentId);
    for (const entry of wakes) {
      const sent = yield* deps
        .send(environmentId, { id: entry.id, botName: entry.wake.botName, text: entry.wake.text })
        .pipe(Effect.result);
      if (sent._tag === "Failure" && !deps.isFinal(sent.failure)) return "retry" as const;
      if (sent._tag === "Failure") {
        // The link went away mid-run, or that machine refused this one wake.
        if ((yield* deps.state(environmentId)) === "unlinked")
          return yield* dropUnlinked(environmentId);
        yield* Effect.logWarning("A linked machine refused a bot's wake", {
          environmentId,
          error: sent.failure.message,
        });
      }
      yield* deps.store.removeLinkedDeliveries([entry.id]);
    }
    return "idle" as const;
  });

  const run = Effect.fn("LinkedWakeDelivery.run")(function* (environmentId: EnvironmentId) {
    let retry = RETRY_MIN;
    while (true) {
      const outcome = yield* deliverAll(environmentId).pipe(
        Effect.catch((error) =>
          Effect.logWarning("Could not deliver wakes to a linked machine", {
            environmentId,
            error: error.message,
          }).pipe(Effect.as("retry" as const)),
        ),
      );
      if (outcome === "idle") {
        retry = RETRY_MIN;
        yield* queuedSignal.wait(environmentId);
        continue;
      }
      yield* reachedSignal
        .wait(environmentId)
        .pipe(Effect.timeoutOrElse({ duration: retry, orElse: () => Effect.void }));
      retry = Duration.min(Duration.times(retry, 2), RETRY_MAX);
    }
  });

  const ensure = (environmentId: EnvironmentId) =>
    FiberMap.run(fibers, environmentId, run(environmentId), { onlyIfMissing: true }).pipe(
      Effect.asVoid,
    );

  // Wakes a restart left undelivered go out again.
  const pending = yield* deps.store.listLinkedDeliveries().pipe(Effect.orElseSucceed(() => []));
  for (const environmentId of new Set(pending.map((entry) => entry.environmentId)))
    yield* ensure(environmentId);

  return {
    /** A wake was just queued for the machine. */
    queued: (environmentId: EnvironmentId) =>
      Effect.andThen(ensure(environmentId), queuedSignal.fire(environmentId)),
    /** The machine just answered something else, so a wake it missed is worth trying now. */
    reached: reachedSignal.fire,
  };
});
