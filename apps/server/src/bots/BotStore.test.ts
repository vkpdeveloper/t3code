import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import {
  BOT_MEMORY_MAX_NOTES,
  BOT_MEMORY_NOTE_MAX_LENGTH,
  BotId,
  ModelSelection,
  ProjectId,
  ThreadId,
} from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Schema from "effect/Schema";
import * as SqlClient from "effect/sql/SqlClient";

import * as ServerConfig from "../config.ts";
import * as SqlitePersistence from "../persistence/Sqlite.ts";
import * as BotStore from "./BotStore.ts";

const layer = BotStore.layer.pipe(
  Layer.provideMerge(
    Layer.mergeAll(
      SqlitePersistence.layerMemory,
      ServerConfig.layerTest(process.cwd(), { prefix: "bot-store-test-" }),
    ),
  ),
  Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
);

const modelSelection = Schema.decodeSync(ModelSelection)({
  instanceId: "codex",
  model: "gpt-5",
});

const insertBot = (id = "bot-1") =>
  Effect.gen(function* () {
    const store = yield* BotStore.BotStore;
    return yield* store.insert({
      id: BotId.make(id),
      name: "Scout",
      pet: "cat",
      instructions: "Watch the build.",
      antiJobs: "",
      threadId: ThreadId.make(`thread-${id}`),
      projectId: ProjectId.make("project-scratch"),
      modelSelection,
      routineModelSelection: null,
      dailyRunCap: null,
    });
  });

it.layer(layer)("BotStore memory", (it) => {
  it.effect("concurrent notes all land and the file stays readable JSON", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot();
      yield* Effect.all(
        Array.from({ length: 8 }, (_, index) => store.addMemory(bot.id, `fact ${index}`)),
        { concurrency: "unbounded" },
      );
      const notes = yield* store.listMemory(bot.id);
      expect(notes.map((note) => note.text).toSorted()).toEqual(
        Array.from({ length: 8 }, (_, index) => `fact ${index}`).toSorted(),
      );
      const fileSystem = yield* FileSystem.FileSystem;
      const raw = yield* fileSystem.readFileString(`${store.folderFor(bot.id)}/memory.json`);
      expect(JSON.parse(raw)).toHaveLength(8);
    }),
  );

  it.effect("repeated skips with nothing run between share one row with a count", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-skips");
      const skip = (reason: string) =>
        store.startActivity({ botId: bot.id, trigger: "routine", runId: null, skipped: reason });
      const first = yield* skip("The bot is paused.");
      expect(yield* skip("The bot is paused.")).toBe(first);
      expect(yield* skip("The bot is paused.")).toBe(first);
      // Another reason, or a run in between, starts a new row.
      yield* skip("The bot reached its limit.");
      yield* store.startActivity({ botId: bot.id, trigger: "routine", runId: null });
      const after = yield* skip("The bot is paused.");
      expect(after).not.toBe(first);
      const entries = yield* store.listActivity(bot.id, 10);
      expect(entries.find((entry) => entry.id === first)?.skipCount).toBe(3);
      expect(entries.find((entry) => entry.id === after)?.skipCount).toBeUndefined();
      expect(entries).toHaveLength(4);
    }),
  );

  it.effect("a cleared chat moves the bot to its new thread and keeps the old one to follow", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-clear");
      const moved = yield* store.moveThread(bot.id, ThreadId.make("thread-bot-clear-2"));
      expect(moved.threadId).toBe("thread-bot-clear-2");
      expect(moved.formerThreadId).toBe(bot.threadId);
      expect(yield* store.findByThreadId(bot.threadId)).toBeNull();
      expect((yield* store.findByThreadId(moved.threadId))?.id).toBe(bot.id);
    }),
  );
});

it("memory caps refuse an oversized note and a full memory with a reason", () => {
  const at = "2026-12-09T00:00:00.000Z";
  const note = (index: number) => ({
    id: `note-${index}` as never,
    text: `fact ${index}`,
    createdAt: at,
    updatedAt: at,
  });
  const full = Array.from({ length: BOT_MEMORY_MAX_NOTES }, (_, index) => note(index));
  expect(BotStore.addMemoryNote(full, note(-1))).toMatch(/Memory is full/);
  expect(
    BotStore.addMemoryNote([], { ...note(0), text: "x".repeat(BOT_MEMORY_NOTE_MAX_LENGTH + 1) }),
  ).toMatch(/at most/);
  expect(BotStore.updateMemoryNote(full, "missing" as never, "text", at)).toBe(
    "No note has that id.",
  );
});

// The table an earlier build created, before bots could be muted or keep their whole conversation.
const legacyBotsTable = Layer.effectDiscard(
  Effect.gen(function* () {
    const sql = yield* SqlClient.SqlClient;
    yield* sql`
      CREATE TABLE bots (
        bot_id TEXT PRIMARY KEY, name TEXT NOT NULL, pet TEXT NOT NULL,
        instructions TEXT NOT NULL, anti_jobs TEXT NOT NULL, thread_id TEXT NOT NULL UNIQUE,
        project_id TEXT NOT NULL, model_selection_json TEXT NOT NULL,
        routine_model_selection_json TEXT, daily_run_cap INTEGER,
        paused INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
      )
    `;
    yield* sql`
      INSERT INTO bots VALUES (
        'bot-old', 'Old', 'cat', '', '', 'thread-old', 'project-scratch',
        ${JSON.stringify(modelSelection)}, NULL, NULL, 0,
        '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z'
      )
    `;
  }),
);

it.layer(
  BotStore.layer.pipe(
    Layer.provideMerge(legacyBotsTable),
    Layer.provideMerge(
      Layer.mergeAll(
        SqlitePersistence.layerMemory,
        ServerConfig.layerTest(process.cwd(), { prefix: "bot-store-legacy-test-" }),
      ),
    ),
    Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
  ),
)("BotStore on a table from an earlier build", (it) => {
  it.effect("keeps its bots readable and adds the later settings", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const botId = BotId.make("bot-old");
      expect((yield* store.get(botId))?.muted).toBe(false);
      expect((yield* store.update(botId, { muted: true })).muted).toBe(true);
      expect((yield* store.get(botId))?.rememberWholeConversation).toBe(false);
      expect(
        (yield* store.update(botId, { rememberWholeConversation: true })).rememberWholeConversation,
      ).toBe(true);
    }),
  );
});
