import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import {
  BotId,
  EnvironmentId,
  MessageId,
  ProjectId,
  RunId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import {
  BOT_MEMORY_MAX_NOTES,
  BOT_MEMORY_NOTE_MAX_LENGTH,
  BotSkillName,
} from "@t3tools/contracts/bot";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Schema from "effect/Schema";
import * as SqlClient from "effect/sql/SqlClient";
import * as TestClock from "effect/testing/TestClock";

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

const insertBot = (id = "bot-1", dailyRunCap: number | null = null) =>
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
      dailyRunCap,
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

  it.effect(
    "skills are the bot's SKILL.md folders, counted per use, deleted without their data",
    () =>
      Effect.gen(function* () {
        const store = yield* BotStore.BotStore;
        const fileSystem = yield* FileSystem.FileSystem;
        const bot = yield* insertBot("bot-skills");
        const folder = store.folderFor(bot.id);
        const skills = `${folder}/.agents/skills`;
        yield* fileSystem.makeDirectory(`${skills}/calories`, { recursive: true });
        yield* fileSystem.writeFileString(
          `${skills}/calories/SKILL.md`,
          "---\nname: calories\ndescription: Log meals: calories by time\n---\nRun log.sh.\n",
        );
        // Not skills: one still being written, and a name that is not one path segment.
        yield* fileSystem.makeDirectory(`${skills}/drafting`, { recursive: true });
        yield* fileSystem.makeDirectory(`${skills}/.hidden`, { recursive: true });
        yield* fileSystem.writeFileString(`${skills}/.hidden/SKILL.md`, "x");
        yield* fileSystem.makeDirectory(`${folder}/data/calories`, { recursive: true });

        const name = BotSkillName.make("calories");
        expect(yield* store.useSkill(bot.id, name)).toMatchObject({
          instructions: expect.stringContaining("Run log.sh."),
          dataFolder: `${folder}/data/calories`,
          uses: 1,
        });
        yield* store.useSkill(bot.id, name);
        expect(yield* store.listSkills(bot.id)).toEqual([
          {
            name: "calories",
            description: "Log meals: calories by time",
            path: `${skills}/calories/SKILL.md`,
            uses: 2,
            lastUsedAt: expect.any(String),
          },
        ]);

        const missing = yield* Effect.flip(store.useSkill(bot.id, BotSkillName.make("notes")));
        expect(missing.message).toBe('No skill is named "notes". Yours: calories.');

        expect(yield* store.deleteSkill(bot.id, name)).toEqual([]);
        expect(yield* fileSystem.exists(`${folder}/data/calories`)).toBe(true);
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

  it.effect("the run taking the daily cap's last slot, and a goal seen met, show on the bot", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-cap", 2);
      const start = (runId: string) =>
        store.startActivity({ botId: bot.id, trigger: "routine", runId: RunId.make(runId) });
      yield* start("run-1");
      yield* start("run-2");
      const goal = {
        _tag: "goal_met",
        threadId: ThreadId.make("thread-parser"),
        title: "PDF parser",
      } as const;
      expect(yield* store.setNotice(bot.id, RunId.make("run-1"), goal)).toBe(true);
      const runs = (yield* store.get(bot.id))?.recentRuns ?? [];
      expect(Object.fromEntries(runs.map((run) => [run.runId, run.notice]))).toEqual({
        "run-1": goal,
        "run-2": { _tag: "daily_limit" },
      });
    }),
  );

  it.effect(
    "a quiet run, a tag and a task's result stay out of the chat however many runs follow",
    () =>
      Effect.gen(function* () {
        const store = yield* BotStore.BotStore;
        const bot = yield* insertBot("bot-hidden");
        const run = (runId: string, trigger: "routine" | "tag" | "task") =>
          store.startActivity({ botId: bot.id, trigger, runId: RunId.make(runId) });
        yield* store.finishActivity({
          activityId: yield* run("run-quiet", "routine"),
          outcome: "stayed_quiet",
        });
        yield* run("run-tag", "tag");
        yield* run("run-task", "task");
        // More runs than the activity log keeps.
        for (let index = 0; index < 520; index += 1) {
          yield* store.finishActivity({
            activityId: yield* run(`run-${index}`, "routine"),
            outcome: "replied",
          });
        }
        expect(yield* store.listHiddenRuns(bot.id)).toEqual({
          whole: expect.arrayContaining(["run-quiet", "run-tag"]),
          prompts: ["run-task"],
        });
        expect((yield* store.listHiddenRuns(bot.id)).whole).toHaveLength(2);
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

  it.effect("a screen watch is saved with the bot until it is turned off", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-screen");
      const since = "2026-12-12T09:00:00.000Z";
      yield* store.setScreenWatch(bot.id, since);
      expect((yield* store.get(bot.id))?.screenWatch).toEqual({ since });
      yield* store.setScreenWatch(bot.id, null);
      expect((yield* store.get(bot.id))?.screenWatch).toBeUndefined();
    }),
  );

  it.effect("records the user's answers on a source's updates only", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-engagement");
      const run = (id: string, source?: string) =>
        Effect.gen(function* () {
          const activityId = yield* store.startActivity({
            botId: bot.id,
            trigger: "routine",
            runId: RunId.make(id),
            ...(source === undefined ? {} : { source }),
          });
          yield* store.finishActivity({ activityId, outcome: "replied" });
        });
      yield* run("run-a", "routine:a");
      yield* run("run-b", "routine:a");
      yield* run("run-other", "routine:b");
      yield* store.noteUpdateReaction(bot.id, RunId.make("run-a"), "👎", true);
      yield* store.noteUpdateReaction(bot.id, RunId.make("run-b"), "👍", true);
      yield* store.noteUpdateReaction(bot.id, RunId.make("run-b"), "👍", false);
      yield* store.noteUserReply(bot.id);
      const updates = yield* store.recentSourceUpdates(bot.id, "routine:a", 5);
      expect(updates).toHaveLength(2);
      expect(updates.map(({ reaction, replied }) => ({ reaction, replied }))).toEqual(
        expect.arrayContaining([
          { reaction: "👎", replied: true },
          { reaction: null, replied: true },
        ]),
      );
      expect(yield* store.recentSourceUpdates(bot.id, "routine:c", 5)).toEqual([]);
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

// The tables an earlier build created, before bots could be muted or keep their whole
// conversation, and before hidden runs had their own table.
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
    yield* sql`
      CREATE TABLE bot_activity (
        activity_id TEXT PRIMARY KEY, bot_id TEXT NOT NULL, trigger TEXT NOT NULL,
        outcome TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT, reason TEXT,
        run_id TEXT, scheduled_task_id TEXT, from_bot_id TEXT
      )
    `;
    yield* sql`
      INSERT INTO bot_activity (activity_id, bot_id, trigger, outcome, started_at, run_id) VALUES
        ('a-1', 'bot-old', 'routine', 'stayed_quiet', '2026-12-01T01:00:00.000Z', 'run-quiet'),
        ('a-2', 'bot-old', 'task', 'replied', '2026-12-01T02:00:00.000Z', 'run-task'),
        ('a-3', 'bot-old', 'routine', 'replied', '2026-12-01T03:00:00.000Z', 'run-said')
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

  it.effect("keeps the runs its chat already left out hidden", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      expect(yield* store.listHiddenRuns(BotId.make("bot-old"))).toEqual({
        whole: ["run-quiet"],
        prompts: ["run-task"],
      });
    }),
  );
});

it.layer(layer)("BotStore message reactions and voice", (it) => {
  it.effect("toggles one reaction per message, author and emoji", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-reactions");
      const change = {
        botId: bot.id,
        threadId: bot.threadId,
        messageId: MessageId.make("message-1"),
        emoji: "👍",
        by: "user" as const,
        excerpt: "Done.",
        on: true,
      };
      expect(yield* store.setMessageReaction(change)).toBe(true);
      expect(yield* store.setMessageReaction(change)).toBe(false);
      expect(yield* store.setMessageReaction({ ...change, by: "bot" })).toBe(true);
      expect((yield* store.listMessageReactions(bot.threadId)).map((r) => r.by)).toEqual([
        "user",
        "bot",
      ]);
      expect(yield* store.recentUserReactions(bot.id, 5)).toEqual([
        { emoji: "👍", excerpt: "Done." },
      ]);
      expect(yield* store.setMessageReaction({ ...change, on: false })).toBe(true);
      expect(yield* store.setMessageReaction({ ...change, on: false })).toBe(false);
      expect((yield* store.listMessageReactions(bot.threadId)).map((r) => r.by)).toEqual(["bot"]);
    }),
  );

  it.effect("keeps a bot's voice and clears it", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-voice");
      expect(bot.voice).toBeNull();
      const voice = { preset: "genz" as const, custom: "short" };
      expect((yield* store.update(bot.id, { voice })).voice).toEqual(voice);
      expect((yield* store.update(bot.id, { voice: null })).voice).toBeNull();
    }),
  );
});

it.layer(layer)("BotStore thread notes", (it) => {
  it.effect("a tag waits for its own bot's answer, and stops waiting once old", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const threadId = ThreadId.make("thread-session");
      const pixel = { name: "Pixel", pet: "cat" };
      const pixelThere = { name: "Pixel", pet: "cat", machine: "vps" };
      yield* store.addThreadNote({
        threadId,
        bot: pixel,
        author: "user",
        text: "why does this fail?",
        status: "waiting",
      });
      yield* store.addThreadNote({
        threadId,
        bot: pixelThere,
        author: "user",
        text: "and you?",
        status: "waiting",
      });
      yield* store.addThreadNote({ threadId, bot: pixel, author: "bot", text: "A flaky clock." });
      yield* store.settleThreadTags({
        threadId,
        bot: { ...pixel, name: "pixel" },
        status: "answered",
      });
      const settled = yield* store.listThreadNotes(threadId);
      expect(settled.notes.map((note) => [note.author, note.bot.machine, note.status])).toEqual([
        ["user", undefined, "answered"],
        ["user", "vps", "waiting"],
        ["bot", undefined, undefined],
      ]);
      yield* TestClock.adjust("31 minutes");
      const later = yield* store.listThreadNotes(threadId);
      expect(later.notes[1]?.status).toBeUndefined();
    }),
  );

  it.effect("a linked machine's bot watches a thread once, with its latest goal", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const threadId = ThreadId.make("thread-watched");
      const watcher = {
        threadId,
        environmentId: EnvironmentId.make("environment-vps"),
        bot: { name: "Goldie", pet: "dog", machine: "vps" },
        recentWakeKeys: [],
      };
      yield* store.putThreadWatcher({ ...watcher, goal: null });
      yield* store.putThreadWatcher({ ...watcher, goal: "tests pass" });
      const [only, ...rest] = yield* store.listThreadWatchers(threadId);
      expect(rest).toEqual([]);
      expect(only?.goal).toBe("tests pass");
      yield* store.removeThreadWatcher(threadId, only?.id ?? "");
      expect((yield* store.listThreadNotes(threadId)).watchers).toEqual([]);
    }),
  );

  // Past the 20 sessions listed with a bot, an old thread still woke it, but it could not answer,
  // save files from or stop watching that thread.
  it.effect("an old watch stays listed, ends quietly and comes back", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("bot-many");
      const projectId = ProjectId.make("project-scratch");
      const oldest = ThreadId.make("thread-oldest");
      yield* store.recordSession(bot.id, {
        threadId: oldest,
        projectId,
        title: "Old",
        watching: true,
      });
      for (let index = 0; index < 25; index += 1) {
        yield* TestClock.adjust("1 second");
        yield* store.recordSession(bot.id, {
          threadId: ThreadId.make(`thread-${index}`),
          projectId,
          title: `Session ${index}`,
          watching: false,
        });
      }
      const listed = (yield* store.get(bot.id))?.sessions ?? [];
      // Every watched session is listed, beyond the newest 20.
      expect(listed).toHaveLength(21);
      expect(listed.some((session) => session.threadId === oldest)).toBe(true);
      expect((yield* store.getSession(bot.id, oldest))?.watching).toBe(true);

      expect(yield* store.endWatch(bot.id, oldest, "archived")).toBe(true);
      expect(yield* store.endWatch(bot.id, oldest, "idle")).toBe(false);
      expect(yield* store.getSession(bot.id, oldest)).toMatchObject({
        watching: false,
        watchEnded: "archived",
      });
      expect(yield* store.listEndedWatches()).toMatchObject([
        { threadId: oldest, reason: "archived" },
      ]);

      expect(yield* store.reviveWatch(bot.id, oldest)).toBe(true);
      expect((yield* store.listWatches()).map((watch) => watch.threadId)).toEqual([oldest]);
      expect(yield* store.listEndedWatches()).toEqual([]);

      // A bot letting go is listed to follow and comes back; clients see a plain stop.
      expect(yield* store.endWatch(bot.id, oldest, "bot")).toBe(true);
      expect((yield* store.listWatches("let-go")).map((watch) => watch.threadId)).toEqual([oldest]);
      expect((yield* store.getSession(bot.id, oldest))?.watchEnded).toBeUndefined();
      expect(yield* store.reviveWatch(bot.id, oldest)).toBe(true);
      expect(yield* store.listWatches("let-go")).toEqual([]);

      // Stopping by hand is not a quiet end, so nothing brings it back.
      yield* store.endWatch(bot.id, oldest, "settled");
      const session = yield* store.getSession(bot.id, oldest);
      if (session === null) throw new Error("expected the session");
      yield* store.setWatching(bot.id, { ...session, watching: false }, null);
      expect((yield* store.getSession(bot.id, oldest))?.watchEnded).toBeUndefined();
      expect(yield* store.reviveWatch(bot.id, oldest)).toBe(false);
    }),
  );

  it.effect("a run's end ends a linked watch only with its wake kept, taken there once", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const threadId = ThreadId.make("thread-linked-wake");
      const environmentId = EnvironmentId.make("environment-vps");
      yield* store.putThreadWatcher({
        threadId,
        environmentId,
        bot: { name: "Goldie", pet: "dog", machine: "vps" },
        goal: null,
        recentWakeKeys: [],
      });
      const [watcher] = yield* store.listThreadWatchers(threadId);
      if (watcher === undefined) return expect.unreachable();
      const wake = {
        _tag: "wake",
        botName: "Goldie",
        threadId,
        title: "Fix the build",
        text: "It finished.",
      } as const;
      yield* store.queueLinkedWake({ watcher, wakeKeys: ["run:1"], endsWatch: true, wake });
      expect(yield* store.listThreadWatchers(threadId)).toEqual([]);
      const [queued] = yield* store.listLinkedDeliveries(environmentId);
      expect(queued?.delivery).toEqual(wake);

      // The machine there takes the wake's id once, however often it is retried.
      expect(yield* store.claimLinkedWake(queued?.id ?? "")).toBe(true);
      expect(yield* store.claimLinkedWake(queued?.id ?? "")).toBe(false);
      expect(yield* store.listLinkedDeliveries()).toHaveLength(1);
    }),
  );
});
