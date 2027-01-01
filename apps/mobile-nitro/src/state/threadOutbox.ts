import { setBackgroundUse } from "@t3tools/client-runtime/connection";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { scopedThreadKey } from "@t3tools/client-runtime/environment";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import {
  type EnvironmentThreadShell,
  threadRuntimeIsActive,
} from "@t3tools/client-runtime/state/shell";
import { visibleThreadRefs } from "@t3tools/client-runtime/state/threads";
import { currentThreadGroup } from "@t3tools/client-runtime/state/thread-groups";
import { asLaunchingThread } from "@t3tools/client-runtime/state/thread-inbox";
import { provideAtomRuntime, runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  pendingThreadCreationShell,
  resolveThreadOutboxDeliveryAction,
  shouldRetryThreadOutboxDelivery,
  threadOutboxRetryDelayMs,
} from "@t3tools/client-runtime/state/thread-outbox";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import {
  CommandId,
  EnvironmentId,
  MessageId,
  ProjectId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import { OrchestrationMessageContext } from "@t3tools/contracts/composerContext";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import { ThreadGroup } from "@t3tools/contracts/orchestrationV2";
import { ProviderInteractionMode, RuntimeMode } from "@t3tools/contracts/providerPolicy";
import { restoreAttachmentOnlyBootstrapPrompt } from "@t3tools/shared/composerContextReferences";
import { modelSelectionsEqual } from "@t3tools/shared/model";
import * as Cause from "effect/Cause";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";

import { connectionAtomRuntime } from "../connection/runtime.ts";
import { OutboxPairings } from "../connection/storage.ts";
import { m as mNow } from "../i18n/messages.ts";
import { readDocumentFileMovedFromCache } from "../platform/documentFile.ts";
import { randomUUID, t3Platform } from "../platform/native.ts";
import {
  discardAttachmentFiles,
  keepAttachmentFiles,
  SavedDraftAttachment,
} from "./attachmentCache.ts";
import { environmentBots } from "./bots.ts";
import {
  restoreDraftAttachments,
  unsentAttachmentsAtom,
  uploadAttachmentsForSend,
} from "./composerAttachments.ts";
import { restoreComposerDraft } from "./composerDrafts.ts";
import { environmentShell } from "./environments.ts";
import { alert } from "../ui/uikit.ts";
import { readPreferences } from "./preferences.ts";
import { appAtomRegistry } from "./registry.ts";
import { environmentSession, serverEnvironment, sessionHasScope } from "./server.ts";
import { offlineEnvironmentIdsAtom, workspaceConnections } from "./threadList.ts";
import {
  composerSettingsAtom,
  environmentThreadDetails,
  environmentThreadShells,
  releaseSavedModelPick,
  threadEnvironment,
  undeliveredThreadKeysAtom,
} from "./threads.ts";
import { gitEnvironment } from "./vcs.ts";
import { clearWhenEnvironmentRemoved } from "../connection/environmentOwnedData.ts";

/**
 * apps/mobile's thread outbox, for new threads and for the messages of a bot's chat: each is saved
 * here first and sent once its environment is connected and this session may operate it, so what
 * was typed offline goes out when the machine is back. apps/mobile keeps one file per message with
 * Expo's file system; the trial keeps one documents file, which the OS never purges.
 */
const OUTBOX_FILE = "thread-outbox.json";

const QueuedNewChat = Schema.Struct({
  environmentId: EnvironmentId,
  pairingId: Schema.optional(Schema.String),
  threadId: ThreadId,
  messageId: MessageId,
  commandId: CommandId,
  text: Schema.String,
  attachments: Schema.Array(SavedDraftAttachment),
  title: Schema.String,
  modelSelection: ModelSelection,
  runtimeMode: RuntimeMode,
  interactionMode: ProviderInteractionMode,
  projectId: ProjectId,
  projectTitle: Schema.String,
  projectCwd: Schema.String,
  workspaceMode: Schema.Literals(["local", "worktree"]),
  /** The checkout's branch, or a new worktree's base; null takes HEAD. */
  branch: Schema.NullOr(Schema.String),
  startFromOrigin: Schema.Boolean,
  /** Tracked repositories a new worktree takes, by path; absent leaves the choice to the server. */
  repositories: Schema.optional(Schema.Array(Schema.String)),
  /** A pull request whose worktree the thread runs in, checked out at its head first. */
  pullRequestReference: Schema.optional(Schema.String),
  /** The group the thread starts in, under the group's name when it is sent. */
  group: Schema.optional(ThreadGroup),
  /** Context chips the first message carries, such as the pull request it is about. */
  context: Schema.optional(OrchestrationMessageContext),
  createdAt: Schema.String,
  /** Why the server refused it; it then waits for Retry or Delete. */
  failure: Schema.optional(Schema.String),
});
export type QueuedNewChat = typeof QueuedNewChat.Type;

/** A message for a thread the server has; each thread's go out one after another, oldest first. */
const QueuedMessage = Schema.Struct({
  environmentId: EnvironmentId,
  pairingId: Schema.optional(Schema.String),
  threadId: ThreadId,
  messageId: MessageId,
  commandId: CommandId,
  text: Schema.String,
  attachments: Schema.Array(SavedDraftAttachment),
  context: Schema.optional(OrchestrationMessageContext),
  /** The model picked for it; absent keeps the thread's. */
  modelSelection: Schema.optional(ModelSelection),
  runtimeMode: RuntimeMode,
  interactionMode: ProviderInteractionMode,
  /** Queue or Steer, when the user picked one for it. */
  followUp: Schema.optional(Schema.Literals(["queue", "steer", "restart"])),
  createdAt: Schema.String,
  /** Why the server refused it; it then waits for Try again, Edit or Delete. */
  failure: Schema.optional(Schema.String),
});
export type QueuedMessage = typeof QueuedMessage.Type;

const OutboxFile = Schema.Struct({
  chats: Schema.Array(Schema.Unknown),
  messages: Schema.optional(Schema.Array(Schema.Unknown)),
});
const decodeFile = Schema.decodeUnknownOption(Schema.fromJsonString(OutboxFile));
const isQueuedNewChat = Schema.is(QueuedNewChat);
const isQueuedMessage = Schema.is(QueuedMessage);
const encodeFile = Schema.encodeSync(
  Schema.fromJsonString(
    Schema.Struct({ chats: Schema.Array(QueuedNewChat), messages: Schema.Array(QueuedMessage) }),
  ),
);

export const threadOutboxAtom = Atom.make<ReadonlyArray<QueuedNewChat>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:thread-outbox"),
);

const queuedMessagesAtom = Atom.make<ReadonlyArray<QueuedMessage>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:thread-outbox:messages"),
);

/** Chats waiting out a retry backoff after a transient failure, or held while a delete is confirmed. */
type MessageIdSet = Readonly<Partial<Record<MessageId, true>>>;
const retryingAtom = Atom.make<MessageIdSet>({}).pipe(Atom.keepAlive);
const heldAtom = Atom.make<MessageIdSet>({}).pipe(Atom.keepAlive);

function toggle(atom: typeof retryingAtom, messageId: MessageId, on: boolean) {
  const { [messageId]: _current, ...rest } = appAtomRegistry.get(atom);
  appAtomRegistry.set(atom, on ? { ...rest, [messageId]: true } : rest);
}

const environmentReadyAtom = Atom.family((environmentId: EnvironmentId) =>
  Atom.make((get) => {
    const connected = get(workspaceConnections.environmentsAtom).some(
      (environment) =>
        environment.environmentId === environmentId && environment.connectionState === "connected",
    );
    return (
      resolveThreadOutboxDeliveryAction({
        isCreation: true,
        threadExists: false,
        shellStatus: get(environmentShell.statusAtom(environmentId)),
        environmentConnected: connected,
      }) === "send" &&
      sessionHasScope(
        get(environmentSession.sessionStateAtom(environmentId)),
        AuthOrchestrationOperateScope,
      )
    );
  }),
);

/** Whether the outbox would send a chat on `environmentId` now. */
export function readEnvironmentReady(environmentId: EnvironmentId): boolean {
  return appAtomRegistry.get(environmentReadyAtom(environmentId));
}

/** The chats whose message and uploads may go out: neither refused nor held. */
const sendableChatsAtom = Atom.make((get) => {
  const held = get(heldAtom);
  return get(threadOutboxAtom).filter(
    (chat) => chat.failure === undefined && held[chat.messageId] !== true,
  );
});

/** Failed sends per chat or message. Not reactive: write it before the atom change that shows it. */
const attempts = new Map<MessageId, number>();

/** The chats the outbox may send now, first sends and retries alike, hidden threads included. */
const dispatchableChatsAtom = Atom.make((get) => {
  const retrying = get(retryingAtom);
  return get(sendableChatsAtom).filter(
    (chat) => retrying[chat.messageId] !== true && get(environmentReadyAtom(chat.environmentId)),
  );
}).pipe(Atom.withLabel("nitro:thread-outbox:dispatchable"));

/**
 * The chats on their first send; the list shows them as launching threads. A retry stays in its
 * Unsent row, so the rows below do not move on every attempt.
 */
export const launchingChatsAtom = Atom.make((get) =>
  visibleThreadRefs(
    get(dispatchableChatsAtom),
    get(environmentThreadShells.hiddenThreadKeysAtom),
  ).filter((chat) => !attempts.has(chat.messageId)),
).pipe(Atom.withLabel("nitro:thread-outbox:sending"));

const messageAction = (get: Atom.AtomContext, { environmentId, threadId }: QueuedMessage) =>
  resolveThreadOutboxDeliveryAction({
    isCreation: false,
    threadExists: get(environmentThreadShells.threadShellsAtom).some(
      (shell) => shell.environmentId === environmentId && shell.id === threadId,
    ),
    shellStatus: get(environmentShell.statusAtom(environmentId)),
    environmentConnected: get(environmentReadyAtom(environmentId)),
  });

/** The messages to send now: the oldest unsent one of each thread that can take it. */
const sendableMessagesAtom = Atom.make((get): ReadonlyArray<QueuedMessage> => {
  const queued = get(queuedMessagesAtom);
  if (queued.length === 0) return queued;
  const heads = new Map<string, QueuedMessage>();
  for (const message of queued) {
    const key = chatThreadKey(message);
    if (message.failure === undefined && !heads.has(key)) heads.set(key, message);
  }
  const retrying = get(retryingAtom);
  return [...heads.values()].filter(
    (message) => retrying[message.messageId] !== true && messageAction(get, message) === "send",
  );
}).pipe(Atom.withLabel("nitro:thread-outbox:sendable-messages"));

/** Messages whose chat is gone: by id, the bot's new chat, or null when no bot has one for it. */
const strandedMessagesAtom = Atom.make((get): ReadonlyMap<MessageId, ThreadId | null> => {
  const stranded = new Map<MessageId, ThreadId | null>();
  for (const message of get(queuedMessagesAtom)) {
    if (messageAction(get, message) !== "remove") continue;
    const chat = get(environmentBots.chatAfterClearAtom(threadKey(message)));
    if (chat !== "unknown") stranded.set(message.messageId, chat);
  }
  return stranded;
}).pipe(Atom.withLabel("nitro:thread-outbox:stranded-messages"));

export type PendingTask = QueuedNewChat & { readonly key: string };

/** apps/mobile's "Unsent" rows: queued chats waiting or being retried, newest first. */
export const pendingTasksAtom = Atom.make((get): ReadonlyArray<PendingTask> => {
  const sending = new Set(get(launchingChatsAtom).map((chat) => chat.messageId));
  return visibleThreadRefs(get(threadOutboxAtom), get(environmentThreadShells.hiddenThreadKeysAtom))
    .filter((chat) => !sending.has(chat.messageId))
    .map((chat) => ({ ...chat, key: `pending-task:${chat.messageId}` }))
    .toSorted((left, right) => right.createdAt.localeCompare(left.createdAt));
}).pipe(Atom.withLabel("nitro:thread-outbox:pending-tasks"));

/** The list's threads, with chats the outbox is sending placed as working, as apps/mobile does. */
export function withLaunchingThreads(
  threads: ReadonlyArray<EnvironmentThreadShell>,
  sending: ReadonlyArray<QueuedNewChat>,
): ReadonlyArray<EnvironmentThreadShell> {
  if (sending.length === 0) return threads;
  const launches = new Map(sending.map((chat) => [`${chat.environmentId}:${chat.threadId}`, chat]));
  const listed = threads.map((thread) => {
    const key = `${thread.environmentId}:${thread.id}`;
    if (!launches.delete(key)) return thread;
    return asLaunchingThread(thread);
  });
  for (const chat of launches.values()) {
    listed.push(
      asLaunchingThread(
        pendingThreadCreationShell(
          {
            ...chat,
            creation: {
              projectId: chat.projectId,
              branch: chat.branch,
              workspaceMode: chat.workspaceMode,
              worktreePath: null,
            },
          },
          chat.title,
        ),
      ),
    );
  }
  return listed;
}

let mutations: Promise<void> = Promise.resolve();
const removalControllers = new Map<EnvironmentId, AbortController>();
let pendingDiskCleanup: Array<QueuedNewChat["attachments"][number]> | undefined;

// Removal invalidates work immediately, even while cleanup waits for a pending write.
function removalSignal(environmentId: EnvironmentId) {
  let controller = removalControllers.get(environmentId);
  if (!controller) {
    controller = new AbortController();
    removalControllers.set(environmentId, controller);
  }
  return controller.signal;
}

function runSerialized<T>(fn: () => Promise<T>): Promise<T> {
  const result = mutations.then(fn);
  mutations = result.then(
    () => undefined,
    () => undefined,
  );
  return result;
}

/** A chat's thread key; passing the chat itself would key by its project. */
const chatThreadKey = (chat: Pick<QueuedNewChat, "environmentId" | "threadId">) =>
  scopedThreadKey({ environmentId: chat.environmentId, threadId: chat.threadId });

function publishOutbox(chats: ReadonlyArray<QueuedNewChat>) {
  void keepAttachmentFiles(chats.flatMap((chat) => chat.attachments));
  // Keys first: setting the outbox can drain and deliver synchronously, publishing a newer list.
  appAtomRegistry.set(undeliveredThreadKeysAtom, new Set(chats.map(chatThreadKey)));
  appAtomRegistry.set(threadOutboxAtom, chats);
}

const readMessages = () => appAtomRegistry.get(queuedMessagesAtom);

function publishMessages(messages: ReadonlyArray<QueuedMessage>) {
  void keepAttachmentFiles(messages.flatMap((message) => message.attachments));
  appAtomRegistry.set(queuedMessagesAtom, messages);
}

async function writeOutbox(
  chats: ReadonlyArray<QueuedNewChat>,
  messages: ReadonlyArray<QueuedMessage> = readMessages(),
): Promise<void> {
  await t3Platform().writeDocumentFile(OUTBOX_FILE, encodeFile({ chats, messages }));
  if (pendingDiskCleanup) {
    discardAttachmentFiles(pendingDiskCleanup);
    pendingDiskCleanup = undefined;
  }
}

const readOutbox = () => appAtomRegistry.get(threadOutboxAtom);

// Delivery and machine removal are final even if saving fails. The next successful
// write persists the whole list, so only then can we discard the old file's attachments.
function settleChats(matches: (chat: QueuedNewChat) => boolean, failure?: string) {
  return runSerialized(async () => {
    const current = readOutbox();
    if (!pendingDiskCleanup && !current.some(matches)) return;
    const chats = current.flatMap((chat) => {
      if (!matches(chat)) return [chat];
      attempts.delete(chat.messageId);
      if (failure !== undefined) return [{ ...chat, failure }];
      (pendingDiskCleanup ??= []).push(...chat.attachments);
      return [];
    });
    publishOutbox(chats);
    await writeOutbox(chats).catch(() => undefined);
  });
}

/** `settleChats` for messages: takes the matching ones out, or marks them refused. */
function settleMessages(matches: (message: QueuedMessage) => boolean, failure?: string) {
  return runSerialized(async () => {
    const current = readMessages();
    if (!current.some(matches)) return;
    const messages = current.flatMap((message) => {
      if (!matches(message)) return [message];
      attempts.delete(message.messageId);
      if (failure !== undefined) return [{ ...message, failure }];
      (pendingDiskCleanup ??= []).push(...message.attachments);
      return [];
    });
    publishMessages(messages);
    await writeOutbox(readOutbox(), messages).catch(() => undefined);
  });
}
const inFlight = new Set<MessageId>();

/**
 * A delivered chat's first message, shown on its thread until the server's projection lists it,
 * as apps/mobile keeps acknowledged messages: worktree setup runs before the message lands.
 */
type DeliveredChat = Pick<
  QueuedNewChat,
  "environmentId" | "threadId" | "messageId" | "text" | "createdAt" | "failure"
> & {
  readonly attachments: QueuedNewChat["attachments"] | ReadonlyArray<ChatAttachment>;
};
const deliveredChatsAtom = Atom.make<ReadonlyArray<DeliveredChat>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:thread-outbox:delivered"),
);

export type PendingThreadMessage = DeliveredChat;

/**
 * The first message of a new thread whose thread shows nothing yet: still in the outbox, or
 * delivered while the server prepares its worktree before listing the message.
 */
export const threadPendingMessageAtom = Atom.family((key: string) =>
  Atom.make((get): PendingThreadMessage | null => {
    const matches = (chat: DeliveredChat) => chatThreadKey(chat) === key;
    const queued = get(threadOutboxAtom).find(matches);
    if (queued !== undefined) return queued;
    return get(deliveredChatsAtom).find(matches) ?? null;
  }),
);

let stopPruningDelivered: (() => void) | null = null;

/** Retires delivered stand-ins once their thread lists anything, so a rollback can't revive one. */
function pruneDelivered() {
  const shells = appAtomRegistry.get(environmentThreadShells.threadShellsAtom);
  const listed = new Set(
    shells.flatMap((shell) =>
      shell.visibleItemCount > 0
        ? [scopedThreadKey({ environmentId: shell.environmentId, threadId: shell.id })]
        : [],
    ),
  );
  const delivered = appAtomRegistry.get(deliveredChatsAtom);
  const pending = delivered.filter((chat) => !listed.has(chatThreadKey(chat)));
  if (pending.length !== delivered.length) appAtomRegistry.set(deliveredChatsAtom, pending);
  if (pending.length === 0) {
    stopPruningDelivered?.();
    stopPruningDelivered = null;
  }
}

function finish(chat: QueuedNewChat, attachments: DeliveredChat["attachments"] = chat.attachments) {
  releaseSavedModelPick(chat, chat.modelSelection);
  const { environmentId, threadId, messageId, text, createdAt } = chat;
  appAtomRegistry.set(deliveredChatsAtom, [
    ...appAtomRegistry.get(deliveredChatsAtom),
    { environmentId, threadId, messageId, text, createdAt, attachments },
  ]);
  stopPruningDelivered ??= appAtomRegistry.subscribe(
    environmentThreadShells.threadShellsAtom,
    pruneDelivered,
  );
  pruneDelivered();
  return settleChats((current) => current.messageId === chat.messageId);
}

function scheduleRetry({ messageId }: Pick<QueuedNewChat, "messageId">) {
  const attempt = (attempts.get(messageId) ?? 0) + 1;
  attempts.set(messageId, attempt);
  toggle(retryingAtom, messageId, true);
  setTimeout(() => toggle(retryingAtom, messageId, false), threadOutboxRetryDelayMs(attempt));
}

/** A refused chat stays listed as Unsent for Retry or Delete; the alert says why it stopped. */
function fail(chat: QueuedNewChat, message: string) {
  alert(mNow(msg("Could not start thread")), message);
  return settleChats((current) => current.messageId === chat.messageId, message);
}

/**
 * One `startTurn` whose bootstrap creates the thread and, for a new worktree, prepares it first,
 * as apps/mobile's outbox delivers a new task. A thread the server already has was delivered.
 */
async function deliver(chat: QueuedNewChat) {
  const signal = removalSignal(chat.environmentId);
  inFlight.add(chat.messageId);
  try {
    const delivered = appAtomRegistry
      .get(environmentThreadShells.threadShellsAtom)
      .some((shell) => shell.environmentId === chat.environmentId && shell.id === chat.threadId);
    if (delivered) {
      await finish(chat);
      return;
    }
    const uploaded = await uploadAttachmentsForSend(chat.environmentId, chat.attachments, signal);
    if (signal.aborted) return;
    if (uploaded._tag === "Failed") {
      if (uploaded.temporary || !readEnvironmentReady(chat.environmentId)) scheduleRetry(chat);
      else await fail(chat, uploaded.message);
      return;
    }
    const workspace = await pullRequestWorkspace(chat, signal);
    if (workspace === null || signal.aborted) return;
    const isWorktree = workspace.workspaceMode === "worktree";
    const result = await runAtomCommand(
      appAtomRegistry,
      threadEnvironment.startTurn,
      {
        environmentId: chat.environmentId,
        input: {
          commandId: chat.commandId,
          creationSource: "mobile",
          threadId: chat.threadId,
          message: {
            messageId: chat.messageId,
            role: "user",
            text: restoreAttachmentOnlyBootstrapPrompt(chat.text, uploaded.references.length > 0),
            attachments: uploaded.references,
            ...(chat.context ? { context: chat.context } : {}),
          },
          modelSelection: chat.modelSelection,
          titleSeed: chat.title,
          runtimeMode: chat.runtimeMode,
          interactionMode: chat.interactionMode,
          bootstrap: {
            createThread: {
              projectId: chat.projectId,
              title: chat.title,
              modelSelection: chat.modelSelection,
              runtimeMode: chat.runtimeMode,
              interactionMode: chat.interactionMode,
              branch: workspace.branch,
              worktreePath: workspace.worktreePath,
              createdAt: chat.createdAt,
              ...(chat.group &&
              appAtomRegistry.get(serverEnvironment.threadGroupsEnabledAtom(chat.environmentId))
                ? {
                    group: currentThreadGroup(
                      chat.group,
                      appAtomRegistry.get(environmentThreadShells.threadShellsAtom),
                    ),
                  }
                : {}),
            },
            ...(isWorktree
              ? {
                  prepareWorktree: {
                    projectCwd: chat.projectCwd,
                    baseBranch: chat.branch ?? "HEAD",
                    ...(chat.startFromOrigin ? { startFromOrigin: true } : {}),
                    ...(chat.repositories === undefined
                      ? {}
                      : { repositories: chat.repositories.map((path) => ({ path })) }),
                  },
                  runSetupScript: true,
                }
              : {}),
          },
          createdAt: chat.createdAt,
        },
      },
      { reportFailure: false, signal },
    );
    if (signal.aborted) return;
    if (result._tag === "Success") {
      await finish(chat, uploaded.references);
      return;
    }
    await retryOrFail(chat, result.cause, mNow(msg("The thread could not be started.")));
  } catch (error) {
    if (!signal.aborted) throw error;
  } finally {
    inFlight.delete(chat.messageId);
  }
}

function retryOrFail(chat: QueuedNewChat, cause: Cause.Cause<unknown>, fallback: string) {
  const error = Cause.squash(cause);
  if (Cause.hasInterrupts(cause) || shouldRetryThreadOutboxDelivery(error)) {
    scheduleRetry(chat);
    return Promise.resolve();
  }
  return fail(
    chat,
    error instanceof Error ? (errorDisplayMessage(error, mNow) ?? error.message) : fallback,
  );
}

/**
 * Where the thread runs. A thread started from a pull request first gets the PR's worktree at its
 * head, as apps/mobile's outbox prepares it; null when that failed and the chat was settled.
 */
async function pullRequestWorkspace(chat: QueuedNewChat, signal: AbortSignal) {
  // Older builds saved the pull request even for a Current checkout chat.
  if (chat.pullRequestReference === undefined || chat.workspaceMode !== "worktree")
    return { workspaceMode: chat.workspaceMode, branch: chat.branch, worktreePath: null };
  const checkout = await runAtomCommand(
    appAtomRegistry,
    gitEnvironment.preparePullRequestThread,
    {
      environmentId: chat.environmentId,
      input: { cwd: chat.projectCwd, reference: chat.pullRequestReference, mode: "worktree" },
    },
    { reportFailure: false, signal },
  );
  if (signal.aborted) return null;
  if (checkout._tag !== "Success") {
    await retryOrFail(
      chat,
      checkout.cause,
      mNow(msg("The pull request could not be checked out.")),
    );
    return null;
  }
  if (!checkout.value.worktreePath || !checkout.value.isOnPullRequestHead) {
    await fail(
      chat,
      mNow(
        msg(
          "The PR worktree has local changes and could not update to the PR head. Resolve them before trying again.",
        ),
      ),
    );
    return null;
  }
  return {
    workspaceMode: "local" as const,
    branch: checkout.value.branch,
    worktreePath: checkout.value.worktreePath,
  };
}

function drain(sending: ReadonlyArray<QueuedNewChat>) {
  for (const chat of sending) {
    if (!inFlight.has(chat.messageId)) void deliver(chat);
  }
}

/** Messages the server took, shown until their thread lists them. */
const sentMessagesAtom = Atom.make<ReadonlyArray<QueuedMessage>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:thread-outbox:sent-messages"),
);

async function deliverMessage(message: QueuedMessage) {
  const { environmentId, threadId, messageId } = message;
  const signal = removalSignal(environmentId);
  const isThis = (other: QueuedMessage) => other.messageId === messageId;
  inFlight.add(messageId);
  try {
    const uploaded = await uploadAttachmentsForSend(environmentId, message.attachments, signal);
    if (signal.aborted) return;
    if (uploaded._tag === "Failed") {
      if (uploaded.temporary || !readEnvironmentReady(environmentId)) scheduleRetry(message);
      else await settleMessages(isThis, uploaded.message);
      return;
    }
    const shell = appAtomRegistry.get(
      environmentThreadShells.threadShellAtom({ environmentId, threadId }),
    );
    const busy = threadRuntimeIsActive(shell?.runtime ?? null);
    const result = await runAtomCommand(
      appAtomRegistry,
      threadEnvironment.startTurn,
      {
        environmentId,
        input: {
          commandId: message.commandId,
          creationSource: "mobile",
          threadId,
          message: {
            messageId,
            role: "user",
            text: restoreAttachmentOnlyBootstrapPrompt(
              message.text,
              uploaded.references.length > 0,
            ),
            attachments: uploaded.references,
            ...(message.context ? { context: message.context } : {}),
          },
          ...(message.modelSelection ? { modelSelection: message.modelSelection } : {}),
          runtimeMode: message.runtimeMode,
          interactionMode: message.interactionMode,
          // "auto" lets the server steer, queue or start: this thread may not be loaded here.
          dispatchMode:
            message.followUp ??
            (busy && readPreferences().followUpBehavior === "queue" ? "queue" : "auto"),
          resendAfterSocketLoss: false,
        },
      },
      { reportFailure: false, signal },
    );
    if (signal.aborted) return;
    if (result._tag === "Success") {
      if (message.modelSelection) releaseSavedModelPick(message, message.modelSelection);
      appAtomRegistry.update(sentMessagesAtom, (sent) => [...sent, message]);
      await settleMessages(isThis);
      return;
    }
    const error = Cause.squash(result.cause);
    // It went to a chat that was cleared meanwhile, and waits for the bot's new chat now.
    const hasMoved = readMessages().find(isThis)?.threadId !== threadId;
    if (hasMoved || Cause.hasInterrupts(result.cause) || shouldRetryThreadOutboxDelivery(error)) {
      scheduleRetry(message);
      return;
    }
    await settleMessages(
      isThis,
      error instanceof Error ? (errorDisplayMessage(error, mNow) ?? error.message) : "",
    );
  } catch (error) {
    if (!signal.aborted) throw error;
  } finally {
    inFlight.delete(messageId);
  }
}

/** Takes messages along to the chat that replaced theirs, else puts them back in the draft. */
function followClearedChats(stranded: ReadonlyMap<MessageId, ThreadId | null>) {
  if (stranded.size === 0) return;
  void runSerialized(async () => {
    const messages = readMessages().flatMap((message) => {
      const chat = stranded.get(message.messageId);
      if (chat === undefined) return [message];
      if (chat !== null) {
        // The old chat can have refused it already, and the server repeats that for its command id.
        const { failure: _failure, ...moved } = message;
        return [{ ...moved, threadId: chat, commandId: CommandId.make(randomUUID()) }];
      }
      const key = chatThreadKey(message);
      restoreComposerDraft(key, message.text, message.context?.records ?? []);
      if (message.attachments.length > 0) {
        restoreDraftAttachments(key, message.environmentId, message.attachments);
      }
      return [];
    });
    publishMessages(messages);
    await writeOutbox(readOutbox(), messages).catch(() => undefined);
  });
}

function drainMessages(sending: ReadonlyArray<QueuedMessage>) {
  for (const message of sending) {
    if (!inFlight.has(message.messageId)) void deliverMessage(message);
  }
}

/** Everything whose uploads are kept going until it is sent. */
const unsentAtom = Atom.make((get) => [
  ...get(sendableChatsAtom),
  ...get(queuedMessagesAtom).filter((message) => message.failure === undefined),
]);

let started: Promise<boolean> | undefined;

function readPairings() {
  return OutboxPairings.pipe(
    Effect.flatten,
    provideAtomRuntime(appAtomRegistry, connectionAtomRuntime),
    Effect.runPromise,
  ).catch(() => null);
}

/**
 * Reads the saved outbox and sends whatever can go. Call once at app start. A failed read
 * resolves false and is retried by the next send, so the saved file is never overwritten unread.
 */
export function startThreadOutbox(): Promise<boolean> {
  started ??= readDocumentFileMovedFromCache(t3Platform(), OUTBOX_FILE).then(
    async (raw) => {
      const saved = raw === undefined ? Option.none() : decodeFile(raw);
      // One unreadable chat drops only itself.
      const chats = Option.isSome(saved) ? saved.value.chats.filter(isQueuedNewChat) : [];
      const messages = Option.isSome(saved)
        ? (saved.value.messages ?? []).filter(isQueuedMessage)
        : [];
      if (chats.length > 0 || messages.length > 0) {
        const pairings = await readPairings();
        if (pairings === null) {
          started = undefined;
          return false;
        }
        const outbox = readOutbox();
        const ids = new Set(outbox.map((chat) => chat.messageId));
        const restored = [...outbox];
        for (const chat of chats) {
          if (pairings.get(chat.environmentId) !== (chat.pairingId ?? null)) {
            (pendingDiskCleanup ??= []).push(...chat.attachments);
          } else if (!ids.has(chat.messageId)) restored.push(chat);
        }
        const restoredMessages = messages.filter((message) => {
          const paired = pairings.get(message.environmentId) === (message.pairingId ?? null);
          if (!paired) (pendingDiskCleanup ??= []).push(...message.attachments);
          return paired;
        });
        if (pendingDiskCleanup) {
          await writeOutbox(restored, restoredMessages).catch(() => undefined);
        }
        if (restored.length > outbox.length) publishOutbox(restored);
        publishMessages(restoredMessages);
      }
      appAtomRegistry.subscribe(
        unsentAtom,
        (unsent) => {
          appAtomRegistry.set(unsentAttachmentsAtom, unsent);
          setBackgroundUse(
            "messages",
            unsent.map(({ environmentId }) => environmentId),
          );
        },
        { immediate: true },
      );
      appAtomRegistry.subscribe(dispatchableChatsAtom, drain, { immediate: true });
      appAtomRegistry.subscribe(sendableMessagesAtom, drainMessages, { immediate: true });
      appAtomRegistry.subscribe(strandedMessagesAtom, followClearedChats, { immediate: true });
      return true;
    },
    () => {
      started = undefined;
      return false;
    },
  );
  return started;
}

/**
 * Saves the chat and resolves once it is on disk, as apps/mobile's outbox does: the outbox sends
 * it from there, so the caller never waits on the server. `queued` when its environment is not
 * ready, so it lists as Unsent rather than starting now. A failed read or write returns null so
 * the caller keeps the draft. Removing the environment discards the draft too.
 */
export async function enqueueNewChat(
  chat: QueuedNewChat,
): Promise<{ readonly queued: boolean } | "removed" | null> {
  const queued = !readEnvironmentReady(chat.environmentId);
  const saved = await saveEntry(chat.environmentId, (pairingId) => {
    const next = [...readOutbox(), { ...chat, pairingId }];
    return { write: () => writeOutbox(next), publish: () => publishOutbox(next) };
  });
  return saved === "saved" ? { queued } : saved;
}

/** Writes an entry, then publishes it, which sends it if it can go. */
async function saveEntry(
  environmentId: EnvironmentId,
  add: (pairingId: string | undefined) => {
    readonly write: () => Promise<void>;
    readonly publish: () => void;
  },
): Promise<"saved" | "removed" | null> {
  const signal = removalSignal(environmentId);
  if (!(await startThreadOutbox())) return signal.aborted ? "removed" : null;
  return runSerialized(async () => {
    const pairings = await readPairings();
    if (signal.aborted) return "removed";
    if (pairings === null) return null;
    const pairingId = pairings.get(environmentId);
    if (pairingId === undefined) return "removed";
    const entry = add(pairingId ?? undefined);
    try {
      await entry.write();
    } catch {
      return signal.aborted ? "removed" : null;
    }
    if (signal.aborted) {
      // Draft cleanup owns the attachments. The queued removal retries a failed rollback.
      pendingDiskCleanup = [];
      await writeOutbox(readOutbox()).catch(() => undefined);
      return "removed";
    }
    entry.publish();
    return "saved";
  });
}

/**
 * Takes a message for `thread` and resolves once it is on disk, so the composer is free for the
 * next one while this one waits its turn. A failed save returns null and the caller keeps the text;
 * the attachment files are the outbox's otherwise.
 */
export async function enqueueMessage(input: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly text: string;
  readonly attachments?: QueuedMessage["attachments"];
  readonly context?: OrchestrationMessageContext;
  /** The model the composer shows; without it, the composer's pick. */
  readonly modelSelection?: ModelSelection | null;
  readonly followUp?: QueuedMessage["followUp"];
}): Promise<"saved" | "removed" | null> {
  // A chat never opened on this phone has no saved copy while its machine is away.
  const thread =
    appAtomRegistry.get(environmentThreadDetails.threadAtom(input))?.projection.thread ??
    appAtomRegistry.get(environmentThreadShells.threadShellAtom(input));
  if (!thread) return null;
  const settings = appAtomRegistry.get(composerSettingsAtom(input));
  const pick = input.modelSelection ?? settings.modelSelection;
  const message: QueuedMessage = {
    environmentId: input.environmentId,
    threadId: input.threadId,
    messageId: MessageId.make(randomUUID()),
    commandId: CommandId.make(randomUUID()),
    text: input.text,
    attachments: input.attachments ?? [],
    context: input.context,
    modelSelection: pick && !modelSelectionsEqual(pick, thread.modelSelection) ? pick : undefined,
    runtimeMode: settings.runtimeMode ?? thread.runtimeMode,
    interactionMode: thread.interactionMode,
    followUp: input.followUp,
    createdAt: new Date().toISOString(),
  };
  return saveEntry(input.environmentId, (pairingId) => {
    const next = [...readMessages(), { ...message, pairingId }];
    return {
      write: () => writeOutbox(readOutbox(), next),
      publish: () => publishMessages(next),
    };
  });
}

/** A message its thread does not list yet: on its way, waiting for its machine, or refused. */
export interface OutgoingMessage extends QueuedMessage {
  readonly state: "sending" | "waiting" | "failed";
}

const NO_OUTGOING: ReadonlyArray<OutgoingMessage> = [];

/** A thread's outgoing messages, oldest first. */
export const outgoingMessagesAtom = Atom.family((key: string) =>
  Atom.make((get): ReadonlyArray<OutgoingMessage> => {
    const isHere = (message: QueuedMessage) => chatThreadKey(message) === key;
    const sent = get(sentMessagesAtom).filter(isHere);
    const queued = get(queuedMessagesAtom).filter(isHere);
    if (sent.length === 0 && queued.length === 0) return NO_OUTGOING;
    const offline = get(offlineEnvironmentIdsAtom);
    const sentIds = new Set(sent.map((message) => message.messageId));
    return [
      ...sent.map((message) => ({ ...message, state: "sending" as const })),
      ...queued.flatMap((message): OutgoingMessage[] =>
        sentIds.has(message.messageId)
          ? []
          : [
              {
                ...message,
                state:
                  message.failure !== undefined
                    ? "failed"
                    : offline.has(message.environmentId)
                      ? "waiting"
                      : "sending",
              },
            ],
      ),
    ];
  }),
);

/** Drops the stand-ins of messages their thread lists now. */
export function retireSentMessages(listed: ReadonlySet<MessageId>): void {
  const sent = appAtomRegistry.get(sentMessagesAtom);
  const left = sent.filter((message) => !listed.has(message.messageId));
  if (left.length !== sent.length) appAtomRegistry.set(sentMessagesAtom, left);
}

/** Sends a refused message again. The server answers a refused command id from its receipt. */
export function retryQueuedMessage(messageId: MessageId): Promise<void> {
  return runSerialized(async () => {
    const messages = readMessages().map((message) => {
      if (message.messageId !== messageId) return message;
      const { failure: _failure, ...retry } = message;
      return { ...retry, commandId: CommandId.make(randomUUID()) };
    });
    publishMessages(messages);
    await writeOutbox(readOutbox(), messages).catch(() => undefined);
  });
}

/**
 * Takes an unsent message out, to delete it or to write it again; its attachment files are then the
 * caller's. Null when it is being sent.
 */
export function takeQueuedMessage(messageId: MessageId): Promise<QueuedMessage | null> {
  return runSerialized(async () => {
    if (inFlight.has(messageId)) return null;
    const current = readMessages();
    const message = current.find((entry) => entry.messageId === messageId);
    if (message === undefined) return null;
    const next = current.filter((entry) => entry !== message);
    attempts.delete(messageId);
    publishMessages(next);
    await writeOutbox(readOutbox(), next).catch(() => undefined);
    return message;
  });
}

/** Sends a refused chat again. */
export function retryQueuedChat(messageId: MessageId): Promise<boolean> {
  return runSerialized(async () => {
    const chats = readOutbox().map((chat) => {
      if (chat.messageId !== messageId) return chat;
      const { failure: _failure, ...retry } = chat;
      return retry;
    });
    try {
      await writeOutbox(chats);
    } catch {
      alert(
        mNow(msg("Could not start thread")),
        mNow(msg("The task could not be saved to the outbox.")),
      );
      return false;
    }
    publishOutbox(chats);
    return true;
  });
}

/**
 * Keeps an unsent chat from sending while its delete is confirmed; returns the release, or null
 * when another confirmation holds it, whose release would otherwise end both.
 */
export function holdQueuedChat(messageId: MessageId): (() => void) | null {
  if (appAtomRegistry.get(heldAtom)[messageId] === true) return null;
  toggle(heldAtom, messageId, true);
  return () => toggle(heldAtom, messageId, false);
}

type QueuedChatRef = Pick<QueuedNewChat, "environmentId" | "threadId" | "messageId">;

/**
 * A thread the app knows, live or cached, means the chat was sent, also when the answer was lost or
 * the start failed later. Its row is then only a leftover. A chat that left the outbox behind an
 * open dialog, with no thread to show for it, is gone.
 */
export function queuedChatDelivery(chat: QueuedChatRef): "unsent" | "sending" | "sent" | "gone" {
  const { environmentId, threadId, messageId } = chat;
  if (inFlight.has(messageId)) return "sending";
  const matches = (entry: { readonly messageId: MessageId }) => entry.messageId === messageId;
  const shell = environmentThreadShells.threadShellAtom({ environmentId, threadId });
  if (appAtomRegistry.get(shell) !== null || appAtomRegistry.get(deliveredChatsAtom).some(matches))
    return "sent";
  return readOutbox().some(matches) ? "unsent" : "gone";
}

/** Drops a chat's row and its cached files unless it is being sent; resolves what it was. */
export async function removeQueuedChat(ref: QueuedChatRef) {
  const { messageId } = ref;
  const { delivery, chat } = await runSerialized(async () => {
    const delivery = queuedChatDelivery(ref);
    const current = readOutbox();
    const chat = current.find((entry) => entry.messageId === messageId);
    if (delivery === "sending" || chat === undefined) return { delivery };
    const next = current.filter((entry) => entry.messageId !== messageId);
    await writeOutbox(next);
    // The thread can show up while the file is written.
    const written = queuedChatDelivery(ref);
    attempts.delete(messageId);
    publishOutbox(next);
    return { delivery: delivery === "sent" ? delivery : written, chat };
  });
  if (chat !== undefined) discardAttachmentFiles(chat.attachments);
  return delivery;
}

// A removed environment's chats are never sent, even if that machine is paired again.
clearWhenEnvironmentRemoved(async (environmentId) => {
  removalControllers.get(environmentId)?.abort();
  removalControllers.delete(environmentId);
  // An outbox that could not be read is never written, so its file is not overwritten unread.
  if (!(await startThreadOutbox())) return;
  await settleChats((chat) => chat.environmentId === environmentId);
  await settleMessages((message) => message.environmentId === environmentId);
});
