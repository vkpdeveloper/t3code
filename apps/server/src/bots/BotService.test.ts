import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import { CommandId, MessageId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotRecentRun } from "@t3tools/contracts/bot";
import { BotPetId, ImageGenerationUnavailableError } from "@t3tools/contracts/botPets";
import type { OrchestrationV2Run } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as SqlClient from "effect/sql/SqlClient";
import * as Stream from "effect/Stream";
import * as TestClock from "effect/testing/TestClock";

import {
  makeMessage,
  makeTurnItem,
  messageUpdatedEvent,
  runEvent,
  TEST_MODEL_SELECTION,
  turnItemUpdatedEvent,
} from "../../testkit/PersistenceFixtures.ts";
import { makeScheduledTaskServiceLayer } from "../../testkit/ScheduledTaskHarness.ts";
import * as ServerConfig from "../config.ts";
import * as EffectWorker from "../orchestration-v2/EffectWorker.ts";
import * as EventSink from "../orchestration-v2/EventSink.ts";
import * as ProviderRuntimeRecoveryService from "../orchestration-v2/ProviderRuntimeRecoveryService.ts";
import * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import * as SqlitePersistence from "../persistence/Sqlite.ts";
import * as DocumentText from "../provider/DocumentText.ts";
import * as ScheduledTaskService from "../scheduledTasks/ScheduledTaskService.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as BotSecrets from "./BotSecrets.ts";
import * as BotService from "./BotService.ts";
import * as BotStore from "./BotStore.ts";
import * as BotPets from "./pets/BotPets.ts";

/** One start of a server with bots, on the database it shares with the next start. */
const layerServer = (sql: SqlClient.SqlClient) =>
  Layer.fresh(
    BotService.layer.pipe(
      Layer.provideMerge(BotSecrets.layer),
      Layer.provideMerge(makeScheduledTaskServiceLayer({ sql })),
      Layer.provideMerge(
        Layer.mergeAll(
          BotStore.layer,
          DocumentText.layer,
          BotPets.layer.pipe(
            Layer.provide(
              Layer.succeed(BotPets.BotPetImageGeneration, {
                availability: Effect.succeed("no-codex" as const),
                resolve: Effect.fail(new ImageGenerationUnavailableError()),
              }),
            ),
          ),
          ServerSettings.layerTest({ botsEnabled: true }),
        ),
      ),
      Layer.provideMerge(ServerConfig.layerTest(process.cwd(), { prefix: "bot-service-test-" })),
      Layer.provideMerge(Layer.succeed(SqlClient.SqlClient, sql)),
      Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
    ),
  );

/** A moment on this machine's clock, which fixed-time routines run by. */
const localTime = (day: number, hour: number, minute = 0) =>
  DateTime.toEpochMillis(
    DateTime.makeZonedUnsafe(
      { year: 2026, month: 7, day, hour, minute, second: 0, millisecond: 0 },
      { timeZone: DateTime.zoneMakeLocal(), adjustForTimeZone: true },
    ),
  );

const createBot = Effect.fnUntraced(function* (dailyRunCap: number | null = null, name = "Scout") {
  const service = yield* BotService.BotService;
  const { bot, routines } = yield* service.create({
    name,
    pet: BotPetId.make("cat"),
    instructions: "Watch the build.",
    antiJobs: "",
    modelSelection: TEST_MODEL_SELECTION,
    dailyRunCap,
    routines: [
      {
        title: "Morning check",
        prompt: "Check the build.",
        schedule: { type: "fixed_time", timeOfDay: "09:00" },
      },
    ],
    origin: { createdBy: "user", creationSource: "web" },
  });
  const [routine] = routines;
  if (routine === undefined) return yield* Effect.die("The routine was not made.");
  return { bot, routine };
});

const runsOf = (bot: Bot) =>
  ThreadManagementService.ThreadManagementService.use((threads) =>
    threads.getThreadRecords(bot.threadId, ["runs"]),
  ).pipe(Effect.map(({ runs }) => runs));

const messagesOf = (bot: Bot) =>
  ThreadManagementService.ThreadManagementService.use((threads) =>
    threads.getThreadRecords(bot.threadId, ["messages"]),
  ).pipe(Effect.map(({ messages }) => messages.map((message) => message.text)));

const latestRun = (bot: Bot) =>
  runsOf(bot).pipe(
    Effect.flatMap((runs) => {
      const run = runs.at(-1);
      return run === undefined ? Effect.die("No run started.") : Effect.succeed(run);
    }),
  );

const userWrites = Effect.fnUntraced(function* (bot: Bot, text: string) {
  const threads = yield* ThreadManagementService.ThreadManagementService;
  yield* threads.sendToThread({
    projectId: bot.projectId,
    commandId: CommandId.make(text),
    threadId: bot.threadId,
    messageId: MessageId.make(text),
    text,
    attachments: [],
    mode: "queue",
    createdBy: "user",
    creationSource: "web",
  });
  return yield* latestRun(bot);
});

const startRun = Effect.fnUntraced(function* (run: OrchestrationV2Run) {
  const sink = yield* EventSink.EventSinkV2;
  const startedAt = yield* DateTime.now;
  const started = { ...run, status: "running" as const, startedAt };
  yield* sink.write({ events: [runEvent(`start:${run.id}`, "run.updated", started, startedAt)] });
  return started;
});

const endRun = Effect.fnUntraced(function* (
  run: OrchestrationV2Run,
  status: "completed" | "failed",
) {
  const sink = yield* EventSink.EventSinkV2;
  const now = yield* DateTime.now;
  const error = makeTurnItem(run.threadId, TurnItemId.make(`error:${run.id}`), now, {
    type: "error",
    runId: run.id,
    nodeId: run.rootNodeId,
    status: "failed",
    failure: {
      class: "usage_limit",
      message: "You've hit your limit.",
      code: null,
      retryable: null,
      resetAt: "2026-07-01T20:00:00.000Z",
    },
  });
  yield* sink.write({
    events: [
      ...(status === "failed" ? [turnItemUpdatedEvent(`error:${run.id}`, error)] : []),
      runEvent(`end:${run.id}`, "run.updated", { ...run, status, completedAt: now }, now),
    ],
  });
});

/** The bot as clients get it, once `matches`. */
const botWhen = (bot: Bot, matches: (bot: Bot) => boolean) =>
  BotService.BotService.use((service) =>
    service.subscribe().pipe(
      Stream.map(({ bots }) => bots.find(({ id }) => id === bot.id)),
      Stream.filter((current): current is Bot => current !== undefined && matches(current)),
      Stream.runHead,
      Effect.flatMap(Effect.fromOption),
    ),
  );

const latestIs = (outcome: BotRecentRun["outcome"]) => (bot: Bot) =>
  bot.recentRuns[0]?.outcome === outcome;

it.effect("a failed routine says why, also after a restart, and runs again once past the cap", () =>
  Effect.gen(function* () {
    yield* TestClock.setTime(localTime(1, 10));
    const sql = yield* SqlClient.SqlClient;
    const { bot, failedRunId } = yield* Effect.gen(function* () {
      const tasks = yield* ScheduledTaskService.ScheduledTaskService;
      const created = yield* createBot(1);
      yield* tasks.runNow({ id: created.routine.id });
      const run = yield* latestRun(created.bot);
      yield* endRun(run, "failed");
      yield* botWhen(created.bot, latestIs("failed"));
      return { bot: created.bot, failedRunId: run.id };
    }).pipe(Effect.provide(layerServer(sql)));

    yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const before = yield* botWhen(bot, latestIs("failed"));
      expect(before.runsToday).toBe(1);
      yield* TestClock.adjust("1 minute");
      expect(before.recentRuns).toMatchObject([
        {
          runId: failedRunId,
          failure: {
            reason: "usage_limit",
            message: "You've hit your limit.",
            resetsAt: "2026-07-01T20:00:00.000Z",
            about: "Morning check",
            retryable: true,
          },
        },
      ]);

      const retry = service.retryRun({ botId: bot.id, runId: failedRunId });
      const results = yield* Effect.all([Effect.result(retry), Effect.result(retry)], {
        concurrency: "unbounded",
      });
      expect(
        results.map((result) => (result._tag === "Failure" ? result.failure.message : "started")),
      ).toEqual(
        expect.arrayContaining(["started", "That run can't be run again, or it already was."]),
      );
      expect(yield* runsOf(bot)).toHaveLength(2);

      yield* endRun(yield* latestRun(bot), "completed");
      const after = yield* botWhen(bot, latestIs("replied"));
      expect(after.runsToday).toBe(1);
      expect(after.recentRuns[1]).toMatchObject({
        runId: failedRunId,
        failure: { retryable: false },
      });
    }).pipe(Effect.provide(layerServer(sql)));
  }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);

it.effect("a wake a restart cut off says so, and its message can be sent again", () =>
  Effect.gen(function* () {
    yield* TestClock.setTime(localTime(1, 10));
    const sql = yield* SqlClient.SqlClient;
    const { bot, cutRunId } = yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const created = yield* createBot();
      yield* service.receiveLinkedWake({
        to: "Scout",
        machine: "Studio",
        text: "The deploy is done.",
      });
      const run = yield* latestRun(created.bot);
      yield* startRun(run);
      return { bot: created.bot, cutRunId: run.id };
    }).pipe(Effect.provide(layerServer(sql)));

    yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const recovery = yield* ProviderRuntimeRecoveryService.ProviderRuntimeRecoveryService;
      yield* recovery.reconcile("startup");
      // Until this ran, the thread could still go on by itself, which would be no failure.
      yield* EffectWorker.OrchestrationEffectWorkerV2.use((worker) => worker.drain());
      const cut = yield* botWhen(bot, latestIs("failed"));
      expect(cut.recentRuns).toMatchObject([
        { runId: cutRunId, failure: { reason: "stopped", retryable: true } },
      ]);
      yield* TestClock.adjust("1 minute");
      const [sent] = yield* messagesOf(bot);
      yield* service.retryRun({ botId: bot.id, runId: cutRunId });
      expect(yield* messagesOf(bot)).toEqual([sent, sent]);
      yield* endRun(yield* latestRun(bot), "completed");
      expect((yield* botWhen(bot, latestIs("replied"))).recentRuns).toHaveLength(2);
    }).pipe(Effect.provide(layerServer(sql)));
  }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);

it.effect("a routine missed on two days while the machine was off is one entry that can run", () =>
  Effect.gen(function* () {
    yield* TestClock.setTime(localTime(1, 10));
    const sql = yield* SqlClient.SqlClient;
    const { bot } = yield* createBot().pipe(Effect.provide(layerServer(sql)));
    const missed: Array<BotRecentRun> = [];
    for (const day of [2, 3]) {
      yield* TestClock.setTime(localTime(day, 11));
      yield* Effect.gen(function* () {
        const seen = missed.at(-1)?.runId;
        yield* TestClock.adjust("6 seconds");
        const back = yield* botWhen(
          bot,
          ({ recentRuns }) => recentRuns.length > 0 && recentRuns[0]?.runId !== seen,
        );
        missed.push(...back.recentRuns);
        expect(back.runsToday).toBe(0);
        expect(yield* runsOf(bot)).toEqual([]);
      }).pipe(Effect.provide(layerServer(sql)));
    }
    expect(missed).toMatchObject(
      missed.map(() => ({
        outcome: "failed",
        failure: { reason: "missed", about: "Morning check", retryable: true },
      })),
    );
    expect(missed).toHaveLength(2);

    yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const last = missed.at(-1);
      if (last === undefined) return;
      yield* service.retryRun({ botId: bot.id, runId: last.runId });
      expect(yield* messagesOf(bot)).toEqual([expect.stringContaining("Check the build.")]);
    }).pipe(Effect.provide(layerServer(sql)));
  }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);

it.effect("a card asked in the user's own run leaves a notice, and Not now can be undone", () =>
  Effect.gen(function* () {
    yield* TestClock.setTime(localTime(1, 10));
    const sql = yield* SqlClient.SqlClient;
    yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const { bot } = yield* createBot();
      const run = yield* userWrites(bot, "Merge it when it is green.");
      const ask = service.askOk({ bot, title: "Merge #42", detail: "All checks pass." });
      const { cardId } = yield* ask;
      const asked = yield* botWhen(bot, ({ pendingOks }) => pendingOks === 1);
      expect(asked.notice).toMatchObject({
        runId: run.id,
        notice: { _tag: "needs_you", request: "card", cardId, detail: "All checks pass." },
      });

      yield* service.answerOk({ botId: bot.id, cardId, approve: false });
      const declined = yield* botWhen(bot, ({ pendingOks }) => pendingOks === undefined);
      expect(declined.notice).toBeUndefined();
      expect((yield* Effect.flip(ask)).message).toContain("said not now to this today");

      yield* service.undoOk({ botId: bot.id, cardId });
      const store = yield* BotStore.BotStore;
      expect(yield* store.declinedOkTitles(bot.id, "1970-01-01T00:00:00.000Z")).toEqual([]);
      expect(yield* runsOf(bot)).toHaveLength(1);
      yield* service.answerOk({ botId: bot.id, cardId, approve: true });
      expect(yield* messagesOf(bot)).toEqual([
        "Merge it when it is green.",
        expect.stringContaining("approved: Merge #42"),
      ]);
      expect((yield* Effect.flip(service.undoOk({ botId: bot.id, cardId }))).message).toBe(
        "That card can no longer be undone.",
      );
    }).pipe(Effect.provide(layerServer(sql)));
  }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);

it.effect(
  "the last reply and its choices are there after a restart, until the bot runs again",
  () =>
    Effect.gen(function* () {
      yield* TestClock.setTime(localTime(1, 10));
      const sql = yield* SqlClient.SqlClient;
      const lastReplyOf = (bot: Bot) =>
        BotService.BotService.use((service) =>
          service.subscribeLive.pipe(
            Stream.map(({ bots }) => bots.find(({ botId }) => botId === bot.id)?.lastReply?.text),
            Stream.filter((text) => text !== undefined),
            Stream.runHead,
            Effect.flatMap(Effect.fromOption),
          ),
        );
      const bot = yield* Effect.gen(function* () {
        const service = yield* BotService.BotService;
        const sink = yield* EventSink.EventSinkV2;
        const created = yield* createBot();
        const run = yield* startRun(yield* userWrites(created.bot, "Which one?"));
        const reply = makeMessage(run.threadId, MessageId.make("reply"), run.startedAt, {
          runId: run.id,
          text: "Blue or red?",
        });
        yield* sink.write({ events: [messageUpdatedEvent("reply", reply)] });
        expect(yield* lastReplyOf(created.bot)).toBe("Blue or red?");
        const offer = service.offerChoices({ bot: created.bot, choices: ["Blue", "Red"] });
        yield* offer;
        yield* endRun(run, "completed");
        expect((yield* Effect.flip(offer)).message).toBe("This turn has already ended.");
        return created.bot;
      }).pipe(Effect.provide(layerServer(sql)));

      yield* Effect.gen(function* () {
        expect(yield* lastReplyOf(bot)).toBe("Blue or red?");
        const back = yield* botWhen(bot, ({ replyChoices }) => replyChoices !== undefined);
        expect(back.replyChoices?.choices).toEqual(["Blue", "Red"]);
        yield* TestClock.adjust("1 minute");
        yield* startRun(yield* userWrites(bot, "Blue"));
        yield* botWhen(bot, ({ replyChoices }) => replyChoices === undefined);
      }).pipe(Effect.provide(layerServer(sql)));
    }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);

it.effect("the end of quiet hours past midnight tells the user once, if they kept news", () =>
  Effect.gen(function* () {
    yield* TestClock.setTime(Date.parse("2026-07-01T23:40:00.000Z"));
    const sql = yield* SqlClient.SqlClient;
    yield* Effect.gen(function* () {
      const service = yield* BotService.BotService;
      const store = yield* BotStore.BotStore;
      const noticeOf = (bot: Bot) => store.get(bot.id).pipe(Effect.map((now) => now?.notice));
      const wake = Effect.fnUntraced(function* (bot: Bot) {
        yield* service.receiveLinkedWake({ to: bot.name, machine: "Studio", text: "Done." });
        yield* endRun(yield* latestRun(bot), "completed");
        yield* botWhen(bot, latestIs("replied"));
      });
      const { bot: early } = yield* createBot(null, "Early");
      const { bot: late } = yield* createBot(null, "Late");
      for (const bot of [early, late]) {
        yield* service.update({
          botId: bot.id,
          quietHours: { from: "23:50", to: "00:10", timeZone: "UTC" },
        });
      }
      yield* wake(early);
      yield* TestClock.adjust("15 minutes");
      yield* wake(late);
      yield* TestClock.adjust("14 minutes");
      expect(yield* noticeOf(late)).toBeUndefined();

      yield* TestClock.adjust("2 minutes");
      const told = yield* botWhen(late, ({ notice }) => notice !== undefined);
      expect(told.notice?.notice).toEqual({ _tag: "waited" });
      expect(yield* noticeOf(early)).toBeUndefined();
      yield* TestClock.adjust("5 minutes");
      expect((yield* noticeOf(late))?.at).toBe(told.notice?.at);
    }).pipe(Effect.provide(layerServer(sql)));
  }).pipe(Effect.provide(SqlitePersistence.layerMemory)),
);
