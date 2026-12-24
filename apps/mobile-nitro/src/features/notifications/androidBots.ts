import { BotPendingAnswer } from "@t3tools/client-runtime/bot-notices";
import { botUnreadCount } from "@t3tools/client-runtime/bots";
import { scopedThreadKey } from "@t3tools/client-runtime/environment";
import type { EnvironmentBot } from "@t3tools/client-runtime/state/bots";
import { threadKey as botThreadKey } from "@t3tools/client-runtime/state/entities";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  resolveThreadOutboxDeliveryAction,
  shouldRetryThreadOutboxDelivery,
  threadOutboxRetryDelayMs,
} from "@t3tools/client-runtime/state/thread-outbox";
import { resolveThreadListRowStatus } from "@t3tools/client-runtime/state/thread-status";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import { CommandId, EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import {
  type BotPetId,
  BUILT_IN_BOT_PET_SHEET_STATES,
  type BuiltInBotPetId,
  isBuiltInBotPetId,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Cause from "effect/Cause";
import * as Schema from "effect/Schema";
import { msg } from "gt-i18n";
import { Platform } from "nitro-ui-core";

import { m, type MessageResolver } from "../../i18n/messages.ts";
import { onAppStateChange } from "../../platform/deviceSignals.ts";
import { t3Platform } from "../../platform/native.ts";
import { refreshAssetUrl } from "../../state/assets.ts";
import { botPetEnvironment, environmentBots } from "../../state/bots.ts";
import { restoreComposerDraft } from "../../state/composerDrafts.ts";
import { environmentCatalog } from "../../state/environmentCatalog.ts";
import { environmentPresentations, environmentShell } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentSession, serverEnvironment, sessionHasScope } from "../../state/server.ts";
import { environmentThreadShells, threadEnvironment } from "../../state/threads.ts";
import { botNotices } from "../bots/botInAppNotices.ts";
import { BUILT_IN_SHEETS, cropPetCell, petSheetLoader } from "../bots/petSprites.ts";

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
    | { readonly kind: "bundled"; readonly petId: BuiltInBotPetId }
    | {
        readonly kind: "server";
        readonly environmentId: EnvironmentId;
        readonly petId: BotPetId;
        readonly updatedAt: string;
      };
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

// Bundled sheets change only with the app, and an imported image does not tell its own hash.
let appVersion: string | undefined;
const bundledRevision = (petId: BuiltInBotPetId) =>
  `built-in:${petId}:${(appVersion ??= t3Platform().appVersion())}`;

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
      pet = {
        stills: poseStills(bundledRevision(petId), BUILT_IN_BOT_PET_SHEET_STATES, pose),
        sheet: { kind: "bundled", petId },
      };
    } else {
      // Read only for a bot with a custom pet, so other bots cost no request.
      const list = AsyncResult.getOrElse(
        get(botPetEnvironment.list({ environmentId, input: {} })),
        () => null,
      );
      const custom = list?.custom.find((candidate) => candidate.id === bot.pet);
      if (custom !== undefined) {
        const { id, updatedAt } = custom;
        pet = {
          stills: poseStills(`custom:${environmentId}:${id}:${updatedAt}`, custom.states, pose),
          sheet: { kind: "server", environmentId, petId: id, updatedAt },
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
  }).pipe(Atom.withLabel(`nitro:android-bot:${key}`)),
);

const androidBotRowsAtom = Atom.make((get): ReadonlyArray<AndroidBotRow> =>
  get(environmentBots.botKeysAtom).flatMap((key) => get(androidBotRowAtom(key)) ?? []),
).pipe(Atom.withLabel("nitro:android-bots"));

// Native code shows this copy while JS is not running, so it follows the language of the last publish.
const botCopy = (m: MessageResolver) => ({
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
  // An alert about a session that has not finished names its state, by the relay's English status.
  headings: {
    Connecting: m(msg({ context: "what a session a bot started is doing" })`Starting`),
    Working: m(msg({ context: "agent status" })`Working`),
    Approval: m(msg("Approval needed")),
    Input: m(msg("Question for you")),
    Waiting: m(msg("Waiting for an update")),
  },
});

async function petSheet(sheet: AndroidBotPet["sheet"]) {
  if (sheet.kind === "bundled") return BUILT_IN_SHEETS[sheet.petId];
  const { environmentId, petId, updatedAt } = sheet;
  const url = await refreshAssetUrl(environmentId, { _tag: "bot-pet-sheet", petId });
  // The key avatars load the sheet by, so both share one download.
  return url === null ? null : petSheetLoader(`${environmentId}:${petId}:${updatedAt}`, url);
}

/**
 * Crops the pet's stills out of its sheet and saves them natively. The image loader reads a
 * bundled sheet wherever this build keeps it: a drawable resource, or the dev server.
 */
async function cacheStills(
  pet: AndroidBotPet,
  stills: ReadonlyArray<AndroidBotStill>,
): Promise<void> {
  const image = await (await petSheet(pet.sheet))?.loadImage();
  if (image === undefined) return;
  for (const { key, cell } of stills) {
    const still = await cropPetCell(image, cell);
    const { buffer } = await still.toEncodedImageDataAsync("png");
    await t3Platform().cacheAndroidBotStill(key, buffer);
  }
}

let rows: ReadonlyArray<AndroidBotRow> | null = null;
let publishedJson: string | null = null;
// Tried once per launch, so an unreachable server is not asked on every list change.
const triedStills = new Set<string>();

const hasStill = (still: AndroidBotStill) => t3Platform().hasAndroidBotStill(still.key);

async function publish(current: ReadonlyArray<AndroidBotRow>): Promise<void> {
  const json = JSON.stringify({
    bots: current.map(({ entry, bot, asks, pet }) => {
      // A pose whose still is not saved yet shows idle until it is.
      const still = pet?.stills.find(hasStill) ?? pet?.stills[0];
      return {
        ...bot,
        asks: asks === null ? undefined : botNotices.askAlerts(entry, asks, m),
        petKey: still?.key,
      };
    }),
    copy: botCopy(m),
  });
  if (json === publishedJson) return;
  try {
    await t3Platform().publishAndroidBots(json);
    publishedJson = json;
  } catch (error) {
    console.warn("[bots] could not hand the bot list to Android", error);
  }
}

// Notifications take the pet still native code has when they post; a pose changes only with the
// list, never by reposting, since Android rate-limits notification updates.
async function syncNativeOnce(): Promise<void> {
  const current = rows;
  if (current === null) return;
  await publish(current);
  let cached = false;
  for (const { pet } of current) {
    if (pet === null) continue;
    const missing = pet.stills.filter((still) => !triedStills.has(still.key) && !hasStill(still));
    if (missing.length === 0) continue;
    for (const still of missing) triedStills.add(still.key);
    await cacheStills(pet, missing).catch(() => undefined);
    cached = true;
  }
  if (cached) await publish(current);
}

let syncing = false;
let syncAgain = false;

async function syncNative(): Promise<void> {
  if (syncing) {
    syncAgain = true;
    return;
  }
  syncing = true;
  try {
    do {
      syncAgain = false;
      await syncNativeOnce();
    } while (syncAgain);
  } finally {
    syncing = false;
  }
}

/** Republishes the copy native code shows, after the app language changes. */
export function republishAndroidBots(): void {
  if (Platform.OS === "android") void syncNative();
}

const PendingReply = Schema.Struct({
  id: MessageId,
  commandId: CommandId,
  environmentId: EnvironmentId,
  threadId: ThreadId,
  text: Schema.String,
});
const PendingMute = Schema.Struct({
  id: Schema.String,
  environmentId: EnvironmentId,
  threadId: ThreadId,
});
const decodeActions = Schema.decodeUnknownSync(
  Schema.fromJsonString(
    Schema.Struct({
      replies: Schema.Array(PendingReply),
      mutes: Schema.Array(PendingMute),
      answers: Schema.Array(BotPendingAnswer),
    }),
  ),
);
const readActions = () => decodeActions(t3Platform().getAndroidBotActions());

/** Resolves once `atom` holds a value, however long that takes. */
function firstValue<A>(atom: Atom.Atom<A | null>): Promise<A> {
  return new Promise((resolve) => {
    const current = appAtomRegistry.get(atom);
    if (current !== null) return resolve(current);
    const stop = appAtomRegistry.subscribe(atom, (value) => {
      if (value === null) return;
      stop();
      resolve(value);
    });
  });
}

/** Null until the environment is connected; "gone" once it was removed from this device. */
const environmentReachAtom = (environmentId: EnvironmentId) =>
  Atom.make((get): "connected" | "gone" | null => {
    const catalog = get(environmentCatalog.catalogValueAtom);
    if (catalog.isReady && !catalog.entries.has(environmentId)) return "gone";
    const phase = get(environmentPresentations.connectionPhaseAtom(environmentId));
    return phase === "connected" ? "connected" : null;
  });

/**
 * The thread a reply goes to, once it can be sent: its bot's new chat when that was cleared since.
 * "gone" when there is none.
 */
function replyTargetAtom(ref: ScopedThreadRef) {
  const reachAtom = environmentReachAtom(ref.environmentId);
  return Atom.make((get) => {
    const reach = get(reachAtom);
    if (reach === "gone") return reach;
    const chat = get(environmentBots.chatAfterClearAtom(botThreadKey(ref)));
    const moved = chat === null || chat === "unknown" ? ref : { ...ref, threadId: chat };
    const thread = get(environmentThreadShells.quietThreadShellAtom(moved));
    const action = resolveThreadOutboxDeliveryAction({
      isCreation: false,
      threadExists: thread !== null,
      shellStatus: get(environmentShell.statusAtom(ref.environmentId)),
      environmentConnected: reach === "connected",
    });
    if (action === "remove") return chat === null ? ("gone" as const) : null;
    const canSend =
      action === "send" &&
      sessionHasScope(
        get(environmentSession.sessionStateAtom(ref.environmentId)),
        AuthOrchestrationOperateScope,
      );
    return canSend ? thread : null;
  });
}

/**
 * Sends one reply, waiting for its server as long as it takes. It keeps its command id, so a send
 * whose answer was lost is not posted twice.
 */
async function sendReply(reply: typeof PendingReply.Type): Promise<void> {
  const ref = { environmentId: reply.environmentId, threadId: reply.threadId };
  for (let attempt = 1; ; attempt += 1) {
    const thread = await firstValue(replyTargetAtom(ref));
    if (thread === "gone") {
      t3Platform().finishAndroidBotReply(reply.id, false);
      return;
    }
    const result = await runAtomCommand(
      appAtomRegistry,
      threadEnvironment.startTurn,
      {
        environmentId: ref.environmentId,
        input: {
          commandId: reply.commandId,
          creationSource: "mobile",
          threadId: thread.id,
          message: { messageId: reply.id, role: "user", text: reply.text, attachments: [] },
          runtimeMode: thread.runtimeMode,
          interactionMode: thread.interactionMode,
          dispatchMode: "queue",
          resendAfterSocketLoss: false,
        },
      },
      { reportFailure: false },
    );
    if (result._tag === "Success") {
      t3Platform().finishAndroidBotReply(reply.id, true);
      return;
    }
    const retry =
      Cause.hasInterrupts(result.cause) ||
      shouldRetryThreadOutboxDelivery(Cause.squash(result.cause));
    if (!retry) {
      // The server refused it, so the text waits in the chat's composer instead.
      restoreComposerDraft(scopedThreadKey(ref), reply.text, []);
      t3Platform().finishAndroidBotReply(reply.id, false);
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, threadOutboxRetryDelayMs(attempt)));
  }
}

/** Sends a chat's replies in the order they were typed, with any typed meanwhile. */
async function sendReplies(threadKey: string): Promise<void> {
  const next = () => readActions().replies.find((reply) => scopedThreadKey(reply) === threadKey);
  for (let reply = next(); reply !== undefined; reply = next()) await sendReply(reply);
}

/** The bot whose thread this is, once its server can be told and the list has loaded. */
function muteTargetAtom({ environmentId, threadId }: ScopedThreadRef) {
  const reachAtom = environmentReachAtom(environmentId);
  return Atom.make((get): Bot | "gone" | null => {
    const reach = get(reachAtom);
    if (reach !== "connected") return reach;
    const entry = get(environmentBots.environmentBotsAtom).find(
      (candidate) =>
        candidate.environmentId === environmentId && candidate.bot.threadId === threadId,
    );
    return entry?.bot ?? null;
  });
}

/** Tells the server about a bot muted from a notification; a failure waits for the next time. */
async function sendMute(mute: typeof PendingMute.Type): Promise<void> {
  const { environmentId, threadId } = mute;
  const bot = await firstValue(muteTargetAtom({ environmentId, threadId }));
  if (bot !== "gone") {
    const result = await runAtomCommand(
      appAtomRegistry,
      serverEnvironment.updateBot,
      { environmentId, input: { botId: bot.id, muted: true } },
      { label: "bot notification mute", reportFailure: false, reportDefect: false },
    );
    if (result._tag !== "Success") return;
  }
  t3Platform().finishAndroidBotMute(mute.id);
}

async function sendAnswer({ id, ask, answer, chat }: typeof BotPendingAnswer.Type): Promise<void> {
  const typed = chat !== undefined && "choice" in answer ? { ...chat, text: answer.choice } : null;
  // Typed words wait for the machine as a reply does, rather than fail.
  if (typed !== null) await firstValue(environmentReachAtom(typed.environmentId));
  const sent = await botNotices.answerAsk(ask, answer);
  if (sent || typed === null) {
    t3Platform().finishAndroidBotReply(id, sent);
  } else {
    await sendReply({ ...typed, id: MessageId.make(id), commandId: CommandId.make(id) });
  }
}

const sending = new Set<string>();

function sendOnce(key: string, send: () => Promise<void>): void {
  if (sending.has(key)) return;
  sending.add(key);
  void send()
    .catch((error: unknown) => console.warn("[bots] could not send a notification action", error))
    .finally(() => sending.delete(key));
}

/**
 * Sends the replies, mutes and answers made in notifications. Native code keeps each one until it is
 * finished here, so none is lost while JS is not running.
 */
function sendPendingActions(): void {
  let actions: ReturnType<typeof readActions>;
  try {
    actions = readActions();
  } catch (error) {
    console.warn("[bots] could not read notification actions", error);
    return;
  }
  for (const threadKey of new Set(actions.replies.map(scopedThreadKey))) {
    sendOnce(threadKey, () => sendReplies(threadKey));
  }
  for (const mute of actions.mutes) sendOnce(mute.id, () => sendMute(mute));
  for (const answer of actions.answers) sendOnce(answer.id, () => sendAnswer(answer));
}

// At launch the saved bot lists are still being read, and publishing then would show no bots.
const FIRST_PUBLISH_DELAY_MS = 1_000;

/** App-lifetime: keeps native code's bot list current and sends what notifications left. */
export function installAndroidBots(): () => void {
  if (Platform.OS !== "android") return () => {};
  t3Platform().setAndroidBotActionListener(() => {
    sendPendingActions();
    // An alert whose buttons are not known takes them from the next list, changed or not.
    publishedJson = null;
    void syncNative();
  });
  const stopAppState = onAppStateChange((state) => {
    if (state === "active") sendPendingActions();
  });
  sendPendingActions();
  let stopRows: (() => void) | undefined;
  const firstPublish = setTimeout(() => {
    stopRows = appAtomRegistry.subscribe(
      androidBotRowsAtom,
      (next) => {
        rows = next;
        void syncNative();
      },
      { immediate: true },
    );
  }, FIRST_PUBLISH_DELAY_MS);
  return () => {
    clearTimeout(firstPublish);
    stopRows?.();
    stopAppState();
    t3Platform().setAndroidBotActionListener(undefined);
  };
}
