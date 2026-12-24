import { BotId, type EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  BotError,
  type BotThreadGuest,
  BotThreadNote,
  type BotThreadNotesResult,
  BotThreadWatcher,
} from "@t3tools/contracts/bot";
import * as NodeSqliteClient from "@t3tools/shared/nodeSqliteClient";
import * as SecureRandom from "effect/crypto/SecureRandom";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as PubSub from "effect/PubSub";
import * as Schema from "effect/Schema";
import * as Stream from "effect/Stream";
import * as SqlClient from "effect/sql/SqlClient";

const NOTES_LISTED_PER_THREAD = 200;
// A tag the bot has not answered by now reads as no longer waiting.
const TAG_WAITING_MAX_MS = 30 * 60_000;

const decodeNote = Schema.decodeUnknownOption(BotThreadNote);
const decodeWatcher = Schema.decodeUnknownOption(BotThreadWatcher);
const WakeKeysJson = Schema.fromJsonString(Schema.Array(Schema.String));
const decodeWakeKeys = Schema.decodeUnknownOption(WakeKeysJson);
const encodeWakeKeys = Schema.encodeSync(WakeKeysJson);

interface NoteRow {
  readonly note_id: string;
  readonly thread_id: string;
  readonly author: string;
  readonly bot_name: string;
  readonly bot_pet: string;
  readonly bot_machine: string | null;
  readonly text: string;
  readonly status: string | null;
  readonly created_at: string;
}

interface WatcherRow {
  readonly watcher_id: string;
  readonly thread_id: string;
  readonly environment_id: string;
  readonly bot_name: string;
  readonly bot_pet: string;
  readonly bot_machine: string;
  readonly goal: string | null;
  readonly wake_keys_json: string;
  readonly created_at: string;
}

/** A linked machine's bot this server watches a thread for, with what it already told it. */
export interface StoredThreadWatcher extends BotThreadWatcher {
  readonly threadId: ThreadId;
  readonly environmentId: EnvironmentId;
  readonly recentWakeKeys: ReadonlyArray<string>;
}

const guestOf = (name: string, pet: string, machine: string | null): BotThreadGuest => ({
  name,
  pet,
  ...(machine === null ? {} : { machine }),
});

const noteOf = (row: NoteRow, nowMs: number) => {
  const stale = row.status === "waiting" && nowMs - Date.parse(row.created_at) > TAG_WAITING_MAX_MS;
  return decodeNote({
    id: row.note_id,
    threadId: row.thread_id,
    bot: guestOf(row.bot_name, row.bot_pet, row.bot_machine),
    author: row.author,
    text: row.text,
    ...(row.status === null || stale ? {} : { status: row.status }),
    createdAt: row.created_at,
  });
};

const watcherOf = (row: WatcherRow) =>
  decodeWatcher({
    id: row.watcher_id,
    bot: guestOf(row.bot_name, row.bot_pet, row.bot_machine),
    goal: row.goal,
    since: row.created_at,
  }).pipe(
    Option.map((watcher): StoredThreadWatcher => ({
      ...watcher,
      threadId: row.thread_id as ThreadId,
      environmentId: row.environment_id as EnvironmentId,
      recentWakeKeys: Option.getOrElse(decodeWakeKeys(row.wake_keys_json), () => []),
    })),
  );

const sameGuest = (a: BotThreadGuest, b: BotThreadGuest) =>
  a.name.toLowerCase() === b.name.toLowerCase() && (a.machine ?? "") === (b.machine ?? "");

const RemoteName = Schema.Struct({ name: Schema.String, machine: Schema.String });

/**
 * What waits on a linked machine: news for its bot that it has not confirmed, or an answer this
 * server still collects from there for a bot here (`answer`) or a tag in a thread here (`tag`).
 */
export const LinkedDelivery = Schema.Union([
  Schema.TaggedStruct("wake", {
    botName: Schema.String,
    threadId: ThreadId,
    title: Schema.String,
    text: Schema.String,
    /** Stands in for the wakes that expired before the machine could take them; never expires. */
    expired: Schema.optional(Schema.Boolean),
  }),
  Schema.TaggedStruct("answer", { asker: BotId, from: RemoteName, requestId: Schema.String }),
  Schema.TaggedStruct("tag", {
    threadId: ThreadId,
    guest: Schema.Struct({ ...RemoteName.fields, pet: Schema.String }),
    botThreadId: ThreadId,
    requestId: Schema.String,
  }),
]);
export type LinkedDelivery = typeof LinkedDelivery.Type;
const LinkedDeliveryJson = Schema.fromJsonString(LinkedDelivery);
const decodeDelivery = Schema.decodeUnknownOption(LinkedDeliveryJson);
const encodeDelivery = Schema.encodeSync(LinkedDeliveryJson);

export interface StoredLinkedDelivery {
  readonly id: string;
  readonly environmentId: EnvironmentId;
  readonly delivery: LinkedDelivery;
  readonly createdAtMs: number;
}

interface DeliveryRow {
  readonly delivery_id: string;
  readonly environment_id: string;
  readonly payload_json: string;
  readonly created_at: string;
}

// A wake id taken from a linked machine is remembered this long, past any retry of it there.
const RECEIVED_KEPT_MS = 3 * 24 * 60 * 60_000;

/**
 * Bot notes in threads and the watches this server keeps for linked machines' bots. Both belong
 * to the thread, not to a bot here: the thread's server keeps them whichever machine the bot is on.
 * Beside them, what is still owed to or awaited from linked machines, so a restart loses none.
 */
export const makeThreadNotesStore = Effect.gen(function* () {
  const sql = yield* SqlClient.SqlClient;
  const random = yield* SecureRandom.SecureRandom;
  const changes = yield* PubSub.sliding<ThreadId>(64);
  const changed = (threadId: ThreadId) => PubSub.publish(changes, threadId).pipe(Effect.asVoid);
  const failed = (message: string) => (cause: unknown) => new BotError({ message, cause });

  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_thread_notes (
      note_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      author TEXT NOT NULL,
      bot_name TEXT NOT NULL,
      bot_pet TEXT NOT NULL,
      bot_machine TEXT,
      text TEXT NOT NULL,
      status TEXT,
      created_at TEXT NOT NULL
    )
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE INDEX IF NOT EXISTS idx_bot_thread_notes_thread_created
    ON bot_thread_notes(thread_id, created_at)
  `.pipe(Effect.orDie);
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_thread_watchers (
      watcher_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      environment_id TEXT NOT NULL,
      bot_name TEXT NOT NULL,
      bot_pet TEXT NOT NULL,
      bot_machine TEXT NOT NULL,
      goal TEXT,
      wake_keys_json TEXT NOT NULL DEFAULT '[]',
      created_at TEXT NOT NULL,
      UNIQUE (thread_id, environment_id, bot_name)
    )
  `.pipe(Effect.orDie);
  // `received` rows are wake ids a linked machine already delivered here, so a retry wakes no one.
  yield* sql`
    CREATE TABLE IF NOT EXISTS bot_linked_deliveries (
      delivery_id TEXT PRIMARY KEY,
      kind TEXT NOT NULL,
      environment_id TEXT NOT NULL,
      payload_json TEXT NOT NULL,
      created_at TEXT NOT NULL
    )
  `.pipe(Effect.orDie);

  const addNote = Effect.fn("BotStore.addThreadNote")(function* (input: {
    readonly threadId: ThreadId;
    readonly bot: BotThreadGuest;
    readonly author: BotThreadNote["author"];
    readonly text: string;
    readonly status?: "waiting";
  }) {
    const noteId = `note-${yield* random.uuidV4().pipe(Effect.orDie)}`;
    const at = DateTime.formatIso(yield* DateTime.now);
    yield* sql`
      INSERT INTO bot_thread_notes (
        note_id, thread_id, author, bot_name, bot_pet, bot_machine, text, status, created_at
      ) VALUES (
        ${noteId}, ${input.threadId}, ${input.author}, ${input.bot.name}, ${input.bot.pet},
        ${input.bot.machine ?? null}, ${input.text}, ${input.status ?? null}, ${at}
      )
    `.pipe(Effect.mapError(failed("Could not save the note.")));
    yield* changed(input.threadId);
    return noteId;
  });

  /** Ends the bot's waiting tags in the thread, as answered or failed. */
  const settleTags = Effect.fn("BotStore.settleThreadTags")(function* (input: {
    readonly threadId: ThreadId;
    readonly bot: BotThreadGuest;
    readonly status: "answered" | "failed";
  }) {
    const rows = yield* sql<NoteRow>`
      SELECT * FROM bot_thread_notes
      WHERE thread_id = ${input.threadId} AND author = 'user' AND status = 'waiting'
    `.pipe(Effect.mapError(failed("Could not read the notes.")));
    const ids = rows
      .filter((row) => sameGuest(guestOf(row.bot_name, row.bot_pet, row.bot_machine), input.bot))
      .map((row) => row.note_id);
    if (ids.length === 0) return;
    yield* sql`
      UPDATE bot_thread_notes SET status = ${input.status} WHERE ${sql.in("note_id", ids)}
    `.pipe(Effect.mapError(failed("Could not save the note.")));
    yield* changed(input.threadId);
  });

  const listWatchers = Effect.fn("BotStore.listThreadWatchers")(function* (threadId?: ThreadId) {
    const rows = yield* (
      threadId === undefined
        ? sql<WatcherRow>`SELECT * FROM bot_thread_watchers ORDER BY created_at ASC`
        : sql<WatcherRow>`
            SELECT * FROM bot_thread_watchers WHERE thread_id = ${threadId}
            ORDER BY created_at ASC
          `
    ).pipe(NodeSqliteClient.readOnly, Effect.mapError(failed("Could not read the watchers.")));
    return rows.flatMap((row) => Option.toArray(watcherOf(row)));
  });

  const listNotes = Effect.fn("BotStore.listThreadNotes")(function* (threadId: ThreadId) {
    const rows = yield* sql<NoteRow>`
      SELECT * FROM (
        SELECT *, rowid AS seq FROM bot_thread_notes WHERE thread_id = ${threadId}
        ORDER BY created_at DESC, seq DESC LIMIT ${NOTES_LISTED_PER_THREAD}
      ) ORDER BY created_at ASC, seq ASC
    `.pipe(NodeSqliteClient.readOnly, Effect.mapError(failed("Could not read the notes.")));
    const nowMs = DateTime.toEpochMillis(yield* DateTime.now);
    const watchers = yield* listWatchers(threadId);
    return {
      notes: rows.flatMap((row) => Option.toArray(noteOf(row, nowMs))),
      watchers: watchers.map(({ id, bot, goal, since }) => ({ id, bot, goal, since })),
    } satisfies BotThreadNotesResult;
  });

  const subscribeNotes = (threadId: ThreadId) =>
    Stream.concat(
      Stream.fromEffect(listNotes(threadId)),
      Stream.fromPubSub(changes).pipe(
        Stream.filter((changedId) => changedId === threadId),
        Stream.mapEffect(() => listNotes(threadId)),
      ),
    );

  /** Starts a linked machine's bot's watch of a thread here, or changes its goal. */
  const putWatcher = Effect.fn("BotStore.putThreadWatcher")(function* (input: {
    readonly threadId: ThreadId;
    readonly environmentId: EnvironmentId;
    readonly bot: BotThreadGuest & { readonly machine: string };
    readonly goal: string | null;
    readonly recentWakeKeys: ReadonlyArray<string>;
  }) {
    const watcherId = `watch-${yield* random.uuidV4().pipe(Effect.orDie)}`;
    const at = DateTime.formatIso(yield* DateTime.now);
    yield* sql`
      INSERT INTO bot_thread_watchers (
        watcher_id, thread_id, environment_id, bot_name, bot_pet, bot_machine, goal,
        wake_keys_json, created_at
      ) VALUES (
        ${watcherId}, ${input.threadId}, ${input.environmentId}, ${input.bot.name},
        ${input.bot.pet}, ${input.bot.machine}, ${input.goal},
        ${encodeWakeKeys(input.recentWakeKeys)}, ${at}
      )
      ON CONFLICT (thread_id, environment_id, bot_name) DO UPDATE SET goal = excluded.goal
    `.pipe(Effect.mapError(failed("Could not save the watch.")));
    yield* changed(input.threadId);
  });

  const removeWatcher = Effect.fn("BotStore.removeThreadWatcher")(function* (
    threadId: ThreadId,
    watcherId: string,
  ) {
    yield* sql`
      DELETE FROM bot_thread_watchers WHERE thread_id = ${threadId} AND watcher_id = ${watcherId}
    `.pipe(Effect.mapError(failed("Could not stop the watch.")));
    yield* changed(threadId);
  });

  const deliveryOf = (row: DeliveryRow) =>
    decodeDelivery(row.payload_json).pipe(
      Option.map((delivery): StoredLinkedDelivery => ({
        id: row.delivery_id,
        environmentId: row.environment_id as EnvironmentId,
        delivery,
        createdAtMs: Date.parse(row.created_at),
      })),
    );

  const insertDelivery = (
    id: string,
    environmentId: EnvironmentId,
    delivery: LinkedDelivery,
    createdAtMs?: number,
  ) =>
    DateTime.now.pipe(
      Effect.flatMap(
        (now) => sql`
          INSERT INTO bot_linked_deliveries (
            delivery_id, kind, environment_id, payload_json, created_at
          ) VALUES (
            ${id}, ${delivery._tag}, ${environmentId}, ${encodeDelivery(delivery)},
            ${DateTime.formatIso(createdAtMs === undefined ? now : DateTime.makeUnsafe(createdAtMs))}
          )
          ON CONFLICT (delivery_id) DO NOTHING
        `,
      ),
    );

  /** Keeps what is owed to or awaited from a linked machine until it is removed. */
  const addDelivery = Effect.fn("BotStore.addLinkedDelivery")(function* (
    environmentId: EnvironmentId,
    delivery: LinkedDelivery,
  ) {
    const id = `${delivery._tag}-${yield* random.uuidV4().pipe(Effect.orDie)}`;
    yield* insertDelivery(id, environmentId, delivery).pipe(
      Effect.mapError(failed("Could not save what a linked machine is owed.")),
    );
    return id;
  });

  const listDeliveries = Effect.fn("BotStore.listLinkedDeliveries")(function* (
    environmentId?: EnvironmentId,
  ) {
    const rows = yield* (
      environmentId === undefined
        ? sql<DeliveryRow>`
            SELECT * FROM bot_linked_deliveries WHERE kind != 'received'
            ORDER BY created_at ASC, rowid ASC
          `
        : sql<DeliveryRow>`
            SELECT * FROM bot_linked_deliveries
            WHERE kind != 'received' AND environment_id = ${environmentId}
            ORDER BY created_at ASC, rowid ASC
          `
    ).pipe(
      NodeSqliteClient.readOnly,
      Effect.mapError(failed("Could not read what linked machines are owed.")),
    );
    return rows.flatMap((row) => Option.toArray(deliveryOf(row)));
  });

  const removeDeliveries = Effect.fn("BotStore.removeLinkedDeliveries")(function* (
    ids: ReadonlyArray<string>,
  ) {
    if (ids.length === 0) return;
    yield* sql`DELETE FROM bot_linked_deliveries WHERE ${sql.in("delivery_id", ids)}`.pipe(
      Effect.mapError(failed("Could not save what a linked machine is owed.")),
    );
  });

  /** Swaps wakes that waited too long for one that says so, keyed so repeats fold into it. */
  const expireWakes = Effect.fn("BotStore.expireLinkedWakes")(function* (
    expired: ReadonlyArray<StoredLinkedDelivery>,
    notes: ReadonlyArray<{ readonly key: string; readonly delivery: LinkedDelivery }>,
  ) {
    const [first] = expired;
    if (first === undefined) return;
    yield* sql
      .withTransaction(
        Effect.gen(function* () {
          yield* sql`DELETE FROM bot_linked_deliveries WHERE ${sql.in(
            "delivery_id",
            expired.map((entry) => entry.id),
          )}`;
          // In the place of the oldest wake it replaces, so news keeps its order.
          for (const note of notes)
            yield* insertDelivery(note.key, first.environmentId, note.delivery, first.createdAtMs);
        }),
      )
      .pipe(Effect.mapError(failed("Could not save what a linked machine is owed.")));
  });

  /**
   * Queues a wake for a linked machine's bot with the keys that make it news, and ends the watch
   * when it says so, at once: a restart between them neither loses the wake nor repeats it.
   */
  const queueWake = Effect.fn("BotStore.queueLinkedWake")(function* (input: {
    readonly watcher: StoredThreadWatcher;
    readonly wakeKeys: ReadonlyArray<string>;
    readonly endsWatch: boolean;
    readonly wake: Extract<LinkedDelivery, { readonly _tag: "wake" }>;
  }) {
    const id = `wake-${yield* random.uuidV4().pipe(Effect.orDie)}`;
    const { watcher } = input;
    yield* sql
      .withTransaction(
        Effect.gen(function* () {
          yield* insertDelivery(id, watcher.environmentId, input.wake);
          yield* input.endsWatch
            ? sql`DELETE FROM bot_thread_watchers WHERE watcher_id = ${watcher.id}`
            : sql`
                UPDATE bot_thread_watchers SET wake_keys_json = ${encodeWakeKeys(input.wakeKeys)}
                WHERE watcher_id = ${watcher.id}
              `;
        }),
      )
      .pipe(Effect.mapError(failed("Could not save the watch.")));
    if (input.endsWatch) yield* changed(watcher.threadId);
  });

  /** Takes a wake id from a linked machine once; false for one already taken. */
  const claimReceived = Effect.fn("BotStore.claimLinkedWake")(function* (id: string) {
    const now = yield* DateTime.now;
    const cutoff = DateTime.formatIso(DateTime.subtract(now, { milliseconds: RECEIVED_KEPT_MS }));
    return yield* sql
      .withTransaction(
        Effect.gen(function* () {
          yield* sql`
            DELETE FROM bot_linked_deliveries WHERE kind = 'received' AND created_at < ${cutoff}
          `;
          const claimed = yield* sql<{ delivery_id: string }>`
            INSERT INTO bot_linked_deliveries (
              delivery_id, kind, environment_id, payload_json, created_at
            ) VALUES (${`received:${id}`}, 'received', '', '{}', ${DateTime.formatIso(now)})
            ON CONFLICT (delivery_id) DO NOTHING
            RETURNING delivery_id
          `;
          return claimed.length > 0;
        }),
      )
      .pipe(Effect.mapError(failed("Could not save a wake from a linked machine.")));
  });

  const releaseReceived = (id: string) => removeDeliveries([`received:${id}`]);

  return {
    addLinkedDelivery: addDelivery,
    listLinkedDeliveries: listDeliveries,
    removeLinkedDeliveries: removeDeliveries,
    expireLinkedWakes: expireWakes,
    queueLinkedWake: queueWake,
    claimLinkedWake: claimReceived,
    releaseLinkedWake: releaseReceived,
    addThreadNote: addNote,
    settleThreadTags: settleTags,
    listThreadNotes: listNotes,
    subscribeThreadNotes: subscribeNotes,
    listThreadWatchers: listWatchers,
    putThreadWatcher: putWatcher,
    removeThreadWatcher: removeWatcher,
  };
});

export type ThreadNotesStore = Effect.Success<typeof makeThreadNotesStore>;
