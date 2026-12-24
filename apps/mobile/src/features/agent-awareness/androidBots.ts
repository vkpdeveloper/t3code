import { BotPendingAnswer } from "@t3tools/client-runtime/bot-notices";
import { botUnreadCount } from "@t3tools/client-runtime/bots";
import type { EnvironmentBot } from "@t3tools/client-runtime/state/bots";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { resolveThreadListRowStatus } from "@t3tools/client-runtime/state/thread-status";
import { CommandId, EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import {
  BotPetId,
  BUILT_IN_BOT_PET_SHEET_STATES,
  isBuiltInBotPetId,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Schema from "effect/Schema";
import { Asset } from "expo-asset";
import { type M, getMessages, msg } from "gt-react-native";
import { AppRegistry } from "react-native";

import { coalescedRun } from "../../lib/coalescedRun";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { refreshAssetUrl } from "../../state/assets";
import { appAtomRegistry } from "../../state/atom-registry";
import { botPetEnvironment, environmentBots } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { threadComposerErrorsAtom } from "../../state/thread-composer-error";
import { enqueueThreadOutboxMessage, threadOutboxManager } from "../../state/thread-outbox";
import { environmentThreadShells } from "../../state/threads";
import { botNotices } from "../bots/botInAppNotices";
import { BUILT_IN_SHEETS } from "../bots/petSprites";
import {
  type AndroidBotReplyStatus,
  cacheAndroidBotPetStill,
  hasAndroidBotPetStill,
  markAndroidBotAnswerDone,
  markAndroidBotMuteDone,
  markAndroidBotReplyQueued,
  pendingAndroidBotAnswers,
  pendingAndroidBotMutes,
  publishAndroidBots,
  showAndroidBotReplyStatus,
  supportsAndroidBots,
  pendingAndroidBotReplies,
} from "./androidNotifications";
import { threadDeepLink } from "./notificationPayload";

/** A bot as native code keeps it for pushes, replies and the Bots widget. */
interface AndroidBot {
  readonly name: string;
  /** The thread's deep link, as agent activity pushes carry it. */
  readonly path: string;
  readonly muted: boolean;
  readonly unread: number;
}

interface AndroidBotStill {
  /** Names one pose of one revision of the pet, so a still is cropped once. */
  readonly key: string;
  readonly cell: { readonly column: number; readonly row: number };
}

/** Where a bot's still frames come from: a sheet bundled with the app, or one its server keeps. */
interface AndroidBotPet {
  /** Its current pose first, then idle, which shows while the pose's still is not saved yet. */
  readonly stills: ReadonlyArray<AndroidBotStill>;
  readonly sheet:
    | { readonly kind: "bundled"; readonly source: number }
    | { readonly kind: "server"; readonly environmentId: EnvironmentId; readonly petId: BotPetId };
}

interface AndroidBotRow {
  readonly entry: EnvironmentBot;
  readonly bot: AndroidBot;
  /** Null while its machine is out of reach; native code then keeps what it knew. */
  readonly asks: ReturnType<typeof botNotices.openAsks>;
  /** Null for a custom pet whose list has not loaded. */
  readonly pet: AndroidBotPet | null;
}

type AndroidBotPose = "idle" | "needs-you" | "calling";

/** The still a bot's notification shows: it waits on the user, calls another bot, or rests. */
const botPose = (bot: Bot, status: string | null): AndroidBotPose => {
  if (
    (bot.pendingOks ?? 0) > 0 ||
    status === "approval" ||
    status === "input" ||
    status === "request"
  ) {
    return "needs-you";
  }
  return bot.calling?.phase === "calling" ? "calling" : "idle";
};

// Idle keeps the bare revision key, so stills saved before poses existed still count.
const poseStills = (revision: string, states: ReadonlyArray<string>, pose: AndroidBotPose) =>
  [...new Set([pose, "idle"])].map((state): AndroidBotStill => {
    const cell =
      locateBotPetState({ states }, undefined, state) ??
      locateBotPetState({ states }, undefined, "idle");
    return {
      key: state === "idle" ? revision : `${revision}:${state}`,
      cell: { column: cell?.column ?? 0, row: cell?.row ?? 0 },
    };
  });

const androidBotRowAtom = Atom.family((key: string) =>
  Atom.make((get): AndroidBotRow | null => {
    const entry = get(environmentBots.botAtom(key));
    if (entry === null) return null;
    const { environmentId, bot } = entry;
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
            threadUpdatedAt: shell.updatedAt,
          });
    const pose = botPose(bot, shell === null ? null : resolveThreadListRowStatus(shell));
    let pet: AndroidBotPet | null = null;
    const petId: string = bot.pet;
    if (isBuiltInBotPetId(petId)) {
      const source = BUILT_IN_SHEETS[petId];
      pet = {
        stills: poseStills(
          `built-in:${petId}:${Asset.fromModule(source).hash ?? ""}`,
          BUILT_IN_BOT_PET_SHEET_STATES,
          pose,
        ),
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
          stills: poseStills(
            `custom:${environmentId}:${custom.id}:${custom.updatedAt}`,
            custom.states,
            pose,
          ),
          sheet: { kind: "server", environmentId, petId: custom.id },
        };
      }
    }
    return {
      entry,
      bot: {
        name: bot.name,
        path: `/threads/${encodeURIComponent(environmentId)}/${encodeURIComponent(bot.threadId)}`,
        muted: bot.muted,
        unread,
      },
      asks: botNotices.openAsks(get, entry),
      pet,
    };
  }).pipe(Atom.withLabel(`android-bot:${key}`)),
);

const androidBotRowsAtom = Atom.make((get): ReadonlyArray<AndroidBotRow> =>
  get(environmentBots.botKeysAtom).flatMap((key) => get(androidBotRowAtom(key)) ?? []),
).pipe(Atom.withLabel("android-bots"));

// Native code shows this copy while JS is not running, so it follows the language of the last publish.
const botCopy = (m: M) => ({
  channelName: m(msg("Bot updates")),
  needsYouChannelName: m(msg("Bot needs you")),
  open: m(msg({ context: "verb, opens a thread" })`Open`),
  mute: m(msg({ context: "verb, turns a bot's notifications off" })`Mute`),
  you: m(msg("You")),
  reply: m(msg({ context: "verb, answers a message" })`Reply`),
  notSent: m(msg("Not sent yet")),
  failed: m(msg("Couldn't send")),
  locked: m(msg("Unlock your phone first")),
  empty: m(msg("No bots yet")),
  create: m(msg("Create a bot")),
});

/** Saves the pet's stills natively; a server sheet is downloaded once for the crops, then dropped. */
async function cacheStills(
  pet: AndroidBotPet,
  stills: ReadonlyArray<AndroidBotStill>,
): Promise<void> {
  const crop = async (sheetUri: string) => {
    for (const still of stills) await cacheAndroidBotPetStill(still.key, sheetUri, still.cell);
  };
  if (pet.sheet.kind === "bundled") {
    const asset = await Asset.fromModule(pet.sheet.source).downloadAsync();
    if (asset.localUri !== null) await crop(asset.localUri);
    return;
  }
  const url = await refreshAssetUrl(pet.sheet.environmentId, {
    _tag: "bot-pet-sheet",
    petId: pet.sheet.petId,
  });
  if (url === null) return;
  const { File, Paths } = await import("expo-file-system");
  const file = new File(Paths.cache, `t3-bot-pet-sheet-${Date.now()}.png`);
  try {
    await File.downloadFileAsync(url, file);
    await crop(file.uri);
  } finally {
    if (file.exists) file.delete();
  }
}

let rows: ReadonlyArray<AndroidBotRow> = [];
let publishedJson: string | null = null;
// Tried once per launch, so an unreachable server is not asked on every list change.
const triedStills = new Set<string>();

// A pose whose still is not saved yet shows idle until it is.
const shownStill = (pet: AndroidBotPet) =>
  pet.stills.find((still) => hasAndroidBotPetStill(still.key)) ?? pet.stills[0];

async function publish(current: ReadonlyArray<AndroidBotRow>): Promise<void> {
  const m = await getMessages();
  const published = {
    bots: current.map(({ entry, bot, asks, pet }) => ({
      ...bot,
      asks: asks === null ? undefined : botNotices.askAlerts(entry, asks, m),
      petKey: pet === null ? undefined : shownStill(pet)?.key,
    })),
    copy: botCopy(m),
  };
  const json = JSON.stringify(published);
  if (json === publishedJson) return;
  try {
    await publishAndroidBots(published);
    publishedJson = json;
  } catch (error) {
    console.warn("[bots] could not hand the bot list to Android", error);
  }
}

// Notifications take the pet still native code has when they post; a pose changes only with the
// list, never by reposting, since Android rate-limits notification updates.
const syncNative = coalescedRun(async () => {
  const current = rows;
  await publish(current);
  let cached = false;
  for (const { pet } of current) {
    if (pet === null) continue;
    const missing = pet.stills.filter(
      (still) => !triedStills.has(still.key) && !hasAndroidBotPetStill(still.key),
    );
    if (missing.length === 0) continue;
    for (const still of missing) triedStills.add(still.key);
    await cacheStills(pet, missing).catch(() => undefined);
    cached = true;
  }
  if (cached) await publish(current);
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
 * Settles once the send queue delivered the message, the server refused it, or the queue still
 * holds it at the deadline because the server is out of reach.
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
    // A refused message stays in the queue with its reason. Refused before the bots have loaded, it
    // goes back to the composer instead, and gets its error before it leaves the queue.
    const check = () => {
      const queue = appAtomRegistry.get(threadOutboxManager.queuedMessagesByThreadKeyAtom)[key];
      const queued = queue?.find((message) => message.messageId === messageId);
      if (
        queued?.failure !== undefined ||
        appAtomRegistry.get(threadComposerErrorsAtom)[key]?.messageId === messageId
      ) {
        finish("failed");
      } else if (queued === undefined) finish("sent");
    };
    const timer = setTimeout(() => finish("queued"), REPLY_WAIT_MS);
    stops.push(
      appAtomRegistry.subscribe(threadOutboxManager.queuedMessagesByThreadKeyAtom, check),
      appAtomRegistry.subscribe(threadComposerErrorsAtom, check),
    );
    check();
  });
}

const queueBotReply = (reply: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly id: string;
  readonly commandId: string;
  readonly text: string;
}) =>
  enqueueThreadOutboxMessage({
    environmentId: reply.environmentId,
    threadId: reply.threadId,
    messageId: MessageId.make(reply.id),
    commandId: CommandId.make(reply.commandId),
    text: reply.text,
    attachments: [],
    dispatchMode: "queue",
    createdAt: new Date().toISOString(),
  });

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
      await queueBotReply({ ...reply, environmentId, threadId });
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

const decodePendingAnswers = Schema.decodeUnknownSync(
  Schema.fromJsonString(Schema.Array(BotPendingAnswer)),
);
const sendingAnswers = new Map<string, Promise<void>>();

async function sendBotAnswer({ id, ask, answer, chat }: typeof BotPendingAnswer.Type) {
  if (await botNotices.answerAsk(ask, answer)) return true;
  if (chat === undefined || !("choice" in answer)) return false;
  return queueBotReply({ ...chat, id, commandId: id, text: answer.choice }).then(
    () => true,
    () => false,
  );
}

/** Sends the answers given on notifications; one that did not go through gets its buttons back. */
async function sendPendingBotAnswers(): Promise<void> {
  let answers: ReturnType<typeof decodePendingAnswers>;
  try {
    answers = decodePendingAnswers(pendingAndroidBotAnswers());
  } catch (error) {
    console.warn("[bots] could not read notification answers", error);
    return;
  }
  for (const pending of answers) {
    if (sendingAnswers.has(pending.id)) continue;
    const sending = sendBotAnswer(pending)
      .then((sent) => markAndroidBotAnswerDone(pending.id, sent))
      .finally(() => sendingAnswers.delete(pending.id));
    sendingAnswers.set(pending.id, sending);
  }
  await Promise.all(sendingAnswers.values());
}

/** Queues what waits, then stays until the notifications show how each went. */
async function sendPendingBotActions(): Promise<void> {
  await Promise.all([queuePendingBotReplies(), sendPendingBotMutes(), sendPendingBotAnswers()]);
  await Promise.all(watchedReplies);
}

// Also how long the task stays for a request without buttons, such as a long command.
const ASK_WAIT_MS = 25_000;

/** Hands native code the buttons for an alert it posted without them, once its server says. */
async function publishAskFor(path: string): Promise<void> {
  const known = () =>
    appAtomRegistry
      .get(androidBotRowsAtom)
      .some(({ asks }) =>
        asks?.some(({ ask: { ref } }) => threadDeepLink(ref.environmentId, ref.threadId) === path),
      );
  await new Promise<void>((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      stop();
      resolve();
    };
    const timer = setTimeout(finish, ASK_WAIT_MS);
    const stop = appAtomRegistry.subscribe(androidBotRowsAtom, () => {
      if (known()) finish();
    });
    if (known()) finish();
  });
  // The alert takes its buttons from the next list, changed or not.
  publishedJson = null;
  await syncNative();
}

// Native code starts this task for a reply, a mute, an answer, or an alert that lacks its buttons,
// launching JS without a screen if the app was killed. App startup has already connected to every
// saved environment by the time it runs.
if (supportsAndroidBots()) {
  AppRegistry.registerHeadlessTask(
    "T3BotReply",
    () =>
      async ({ alertPath }: { readonly alertPath?: string } = {}) => {
        await Promise.all([
          sendPendingBotActions(),
          alertPath === undefined ? undefined : publishAskFor(alertPath),
        ]);
      },
  );
}

/** App-lifetime: keeps native code's bot list current and sends replies left from before. */
export function installAndroidBots(): () => void {
  if (!supportsAndroidBots()) return () => {};
  void sendPendingBotActions();
  return appAtomRegistry.subscribe(
    androidBotRowsAtom,
    (next) => {
      rows = next;
      void syncNative();
    },
    { immediate: true },
  );
}
