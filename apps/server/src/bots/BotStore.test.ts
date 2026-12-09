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

const modelSelection = Schema.decodeUnknownSync(ModelSelection)({
  instanceId: "codex",
  model: "gpt-5",
});

const insertBot = Effect.gen(function* () {
  const store = yield* BotStore.BotStore;
  return yield* store.insert({
    id: BotId.make("bot-1"),
    name: "Scout",
    pet: "cat",
    instructions: "Watch the build.",
    antiJobs: "",
    threadId: ThreadId.make("thread-bot-1"),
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
      const bot = yield* insertBot;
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
