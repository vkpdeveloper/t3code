import { botUnreadCount } from "@t3tools/client-runtime/bots";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  BOT_PET_BASE_STATES,
  BotPetId,
  CommandId,
  EnvironmentId,
  isBuiltInBotPetId,
  locateBotPetState,
  MessageId,
  ThreadId,
} from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import { AsyncResult, Atom } from "effect/reactivity";
import { Asset } from "expo-asset";
import { msg } from "gt-react-native";
import { AppRegistry } from "react-native";

import { m } from "../../i18n/messages";
import { coalescedRun } from "../../lib/coalescedRun";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { refreshAssetUrl } from "../../state/assets";
import { appAtomRegistry } from "../../state/atom-registry";
import { botPetEnvironment, environmentBots } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { threadComposerErrorsAtom } from "../../state/thread-composer-error";
import { enqueueThreadOutboxMessage, threadOutboxManager } from "../../state/thread-outbox";
import { environmentThreadShells } from "../../state/threads";
import { BUILT_IN_SHEETS } from "../bots/petSprites";
import {
  type AndroidBotReplyStatus,
  cacheAndroidBotPetStill,
  hasAndroidBotPetStill,
  markAndroidBotMuteDone,
  markAndroidBotReplyQueued,
  pendingAndroidBotMutes,
  publishAndroidBots,
  showAndroidBotReplyStatus,
  supportsAndroidBots,
  pendingAndroidBotReplies,
} from "./androidNotifications";

/** A bot as native code keeps it for pushes, replies and the Bots widget. */
interface AndroidBot {
  readonly name: string;
  /** The thread's deep link, as agent activity pushes carry it. */
  readonly path: string;
  readonly muted: boolean;
  readonly unread: number;
}

/** Where a bot's still frame comes from: a sheet bundled with the app, or one its server keeps. */
interface AndroidBotPet {
  /** Names one revision of the pet, so a still is cropped once. */
  readonly key: string;
  readonly cell: { readonly column: number; readonly row: number };
  readonly sheet:
    | { readonly kind: "bundled"; readonly source: number }
    | { readonly kind: "server"; readonly environmentId: EnvironmentId; readonly petId: BotPetId };
}

interface AndroidBotRow {
  readonly bot: AndroidBot;
  /** Null for a custom pet whose list has not loaded. */
  readonly pet: AndroidBotPet | null;
}

const idleCell = (states: ReadonlyArray<string>) => {
  const idle = locateBotPetState({ states }, undefined, "idle");
  return { column: idle?.column ?? 0, row: idle?.row ?? 0 };
};

const androidBotRowsAtom = Atom.make((get): ReadonlyArray<AndroidBotRow> =>
  get(environmentBots.environmentBotsAtom).map(({ environmentId, bot }): AndroidBotRow => {
    const shell = get(
      environmentThreadShells.quietThreadShellAtom({ environmentId, threadId: bot.threadId }),
    );
    const unread =
      shell === null
        ? 0
        : botUnreadCount({
            recentRuns: bot.recentRuns,
            lastVisitedAt: shell.lastVisitedAt,
            latestRun: shell.latestRun,
          });
    let pet: AndroidBotPet | null = null;
    const petId: string = bot.pet;
    if (isBuiltInBotPetId(petId)) {
      const source = BUILT_IN_SHEETS[petId];
      pet = {
        key: `built-in:${petId}:${Asset.fromModule(source).hash ?? ""}`,
        cell: idleCell(BOT_PET_BASE_STATES),
        sheet: { kind: "bundled", source },
      };
    } else {
      // Read only for a bot with a custom pet, so other bots cost no request.
      const list = AsyncResult.getOrElse(
        get(botPetEnvironment.list({ environmentId, input: {} })),
        () => null,
      );
      const custom = list?.custom.find((candidate) => candidate.id === bot.pet);
      if (custom !== undefined) {
        pet = {
          key: `custom:${environmentId}:${custom.id}:${custom.updatedAt}`,
          cell: idleCell(custom.states),
          sheet: { kind: "server", environmentId, petId: custom.id },
        };
      }
    }
    return {
      bot: {
        name: bot.name,
        path: `/threads/${encodeURIComponent(environmentId)}/${encodeURIComponent(bot.threadId)}`,
        muted: bot.muted,
        unread,
      },
      pet,
    };
  }),
).pipe(Atom.withLabel("android-bots"));

// Native code shows this copy while JS is not running, so it follows the language of the last publish.
const botCopy = () => ({
  channelName: m(msg("Bot updates")),
  needsYouChannelName: m(msg("Bot needs you")),
  open: m(msg({ context: "verb, opens a thread" })`Open`),
  mute: m(msg({ context: "verb, turns a bot's notifications off" })`Mute`),
  you: m(msg("You")),
  reply: m(msg({ context: "verb, answers a message" })`Reply`),
  notSent: m(msg("Not sent yet")),
  failed: m(msg("Couldn't send")),
  empty: m(msg("No bots yet")),
  create: m(msg("Create a bot")),
});

/** Saves the pet's still frame natively; a server sheet is downloaded for the crop and dropped. */
async function cacheStill(pet: AndroidBotPet): Promise<boolean> {
  if (pet.sheet.kind === "bundled") {
    const asset = await Asset.fromModule(pet.sheet.source).downloadAsync();
    return (
      asset.localUri !== null && (await cacheAndroidBotPetStill(pet.key, asset.localUri, pet.cell))
    );
  }
  const url = await refreshAssetUrl(pet.sheet.environmentId, {
    _tag: "bot-pet-sheet",
    petId: pet.sheet.petId,
  });
  if (url === null) return false;
  const { File, Paths } = await import("expo-file-system");
  const file = new File(Paths.cache, `t3-bot-pet-sheet-${Date.now()}.png`);
  try {
    await File.downloadFileAsync(url, file);
    return await cacheAndroidBotPetStill(pet.key, file.uri, pet.cell);
  } finally {
    if (file.exists) file.delete();
  }
}

let rows: ReadonlyArray<AndroidBotRow> = [];
let publishedJson: string | null = null;
// Tried once per launch, so an unreachable server is not asked on every list change.
const triedStills = new Set<string>();

const syncNative = coalescedRun(async () => {
  const current = rows;
  const published = {
    bots: current.map(({ bot, pet }) => (pet === null ? bot : { ...bot, petKey: pet.key })),
    copy: botCopy(),
  };
  const json = JSON.stringify(published);
  if (json !== publishedJson) {
    try {
      await publishAndroidBots(published);
      publishedJson = json;
    } catch (error) {
      console.warn("[bots] could not hand the bot list to Android", error);
    }
  }
  // Native code redraws the widget as each still is saved.
  for (const { pet } of current) {
    if (pet === null || triedStills.has(pet.key) || hasAndroidBotPetStill(pet.key)) continue;
    triedStills.add(pet.key);
    await cacheStill(pet).catch(() => false);
  }
});

/** Republishes the copy native code shows, after the app language changes. */
export function republishAndroidBots(): void {
  if (supportsAndroidBots()) void syncNative();
}

const PendingReplies = Schema.Array(
  Schema.Struct({
    id: Schema.String,
    commandId: Schema.String,
    environmentId: Schema.String,
    threadId: Schema.String,
    path: Schema.String,
    text: Schema.String,
  }),
);
const decodePendingReplies = Schema.decodeUnknownSync(Schema.fromJsonString(PendingReplies));

// Long enough for a cold start to reconnect, short of the native task's one-minute limit.
const REPLY_WAIT_MS = 40_000;

/**
 * Settles once the send queue delivered the message, restored it to the composer after the
 * server refused it, or still holds it at the deadline because the server is out of reach.
 */
function replyOutcome(
  environmentId: EnvironmentId,
  threadId: ThreadId,
  messageId: MessageId,
): Promise<AndroidBotReplyStatus> {
  const key = scopedThreadKey(environmentId, threadId);
  return new Promise((resolve) => {
    const stops: Array<() => void> = [];
    let settled = false;
    const finish = (status: AndroidBotReplyStatus) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      for (const stop of stops) stop();
      resolve(status);
    };
    // A refused message gets its error before it leaves the queue.
    const check = () => {
      if (appAtomRegistry.get(threadComposerErrorsAtom)[key]?.messageId === messageId) {
        finish("failed");
        return;
      }
      const queued = appAtomRegistry.get(threadOutboxManager.queuedMessagesByThreadKeyAtom)[key];
      if (!queued?.some((message) => message.messageId === messageId)) finish("sent");
    };
    const timer = setTimeout(() => finish("queued"), REPLY_WAIT_MS);
    stops.push(
      appAtomRegistry.subscribe(threadOutboxManager.queuedMessagesByThreadKeyAtom, check),
      appAtomRegistry.subscribe(threadComposerErrorsAtom, check),
    );
    check();
  });
}

// Outcomes still being watched; the native task stays alive until they are shown.
const watchedReplies = new Set<Promise<void>>();

/**
 * Moves replies typed into bot notifications into the send queue, which keeps them across
 * restarts. Native code keeps a reply until it is queued, so none is lost if JS stops first.
 */
const queuePendingBotReplies = coalescedRun(async () => {
  let replies: typeof PendingReplies.Type;
  try {
    replies = decodePendingReplies(pendingAndroidBotReplies());
  } catch (error) {
    console.warn("[bots] could not read notification replies", error);
    return;
  }
  for (const reply of replies) {
    const environmentId = EnvironmentId.make(reply.environmentId);
    const threadId = ThreadId.make(reply.threadId);
    const messageId = MessageId.make(reply.id);
    try {
      await enqueueThreadOutboxMessage({
        environmentId,
        threadId,
        messageId,
        commandId: CommandId.make(reply.commandId),
        text: reply.text,
        attachments: [],
        dispatchMode: "queue",
        createdAt: new Date().toISOString(),
      });
    } catch (error) {
      console.warn("[bots] could not queue a notification reply", error);
      showAndroidBotReplyStatus(reply.path, "queued");
      continue;
    }
    markAndroidBotReplyQueued(reply.id);
    const watched = replyOutcome(environmentId, threadId, messageId).then((status) =>
      showAndroidBotReplyStatus(reply.path, status),
    );
    watchedReplies.add(watched);
    void watched.finally(() => watchedReplies.delete(watched));
  }
});

const PendingMutes = Schema.Array(
  Schema.Struct({ id: Schema.String, environmentId: Schema.String, threadId: Schema.String }),
);
const decodePendingMutes = Schema.decodeUnknownSync(Schema.fromJsonString(PendingMutes));

/** The bot whose thread this is, once the list has loaded after a cold start. */
function botForThread(environmentId: EnvironmentId, threadId: ThreadId) {
  const find = () =>
    appAtomRegistry
      .get(environmentBots.environmentBotsAtom)
      .find((entry) => entry.environmentId === environmentId && entry.bot.threadId === threadId)
      ?.bot;
  return new Promise<ReturnType<typeof find>>((resolve) => {
    const found = find();
    if (found !== undefined) return resolve(found);
    const timer = setTimeout(() => {
      stop();
      resolve(undefined);
    }, REPLY_WAIT_MS);
    const stop = appAtomRegistry.subscribe(environmentBots.environmentBotsAtom, () => {
      const bot = find();
      if (bot === undefined) return;
      clearTimeout(timer);
      stop();
      resolve(bot);
    });
  });
}

/** Tells the server about bots muted from a notification; one it cannot reach waits for next time. */
const sendPendingBotMutes = coalescedRun(async () => {
  let mutes: typeof PendingMutes.Type;
  try {
    mutes = decodePendingMutes(pendingAndroidBotMutes());
  } catch (error) {
    console.warn("[bots] could not read notification mutes", error);
    return;
  }
  for (const mute of mutes) {
    const environmentId = EnvironmentId.make(mute.environmentId);
    const bot = await botForThread(environmentId, ThreadId.make(mute.threadId));
    if (bot === undefined) continue;
    const result = await runAtomCommand(
      appAtomRegistry,
      serverEnvironment.updateBot,
      { environmentId, input: { botId: bot.id, muted: true } },
      { label: "bot notification mute", reportFailure: false, reportDefect: false },
    );
    if (result._tag === "Success") markAndroidBotMuteDone(mute.id);
  }
});

/** Queues pending replies and mutes, then waits until the notification shows how each went. */
async function sendPendingBotReplies(): Promise<void> {
  await Promise.all([queuePendingBotReplies(), sendPendingBotMutes()]);
  await Promise.all(watchedReplies);
}

// The native reply and mute actions start this task, launching JS without a screen if the app was killed.
// App startup has already connected to every saved environment by the time it runs.
if (supportsAndroidBots()) {
  AppRegistry.registerHeadlessTask("T3BotReply", () => () => sendPendingBotReplies());
}

/** App-lifetime: keeps native code's bot list current and sends replies left from before. */
export function installAndroidBots(): () => void {
  if (!supportsAndroidBots()) return () => {};
  void sendPendingBotReplies();
  return appAtomRegistry.subscribe(
    androidBotRowsAtom,
    (next) => {
      rows = next;
      void syncNative();
    },
    { immediate: true },
  );
}
