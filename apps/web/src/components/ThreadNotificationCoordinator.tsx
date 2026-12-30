import { getMessages, msg, mSource } from "gt-react";
import type { MessageResolver } from "../i18n/messages";
import {
  type BotAnnouncement,
  type BotNoticeMemory,
  observeBotForNotice,
} from "@t3tools/client-runtime/bot-notices";
import { createBotAsks } from "@t3tools/client-runtime/state/bot-notices";
import {
  type EnvironmentThreadShell,
  type PendingSubagentRequest,
  presentThreadShell,
} from "@t3tools/client-runtime/state/models";
import { resolveThreadAlertKinds } from "@t3tools/client-runtime/state/thread-alert-kinds";
import { isShownUnderParent } from "@t3tools/client-runtime/state/threads";
import type { AnyRouter } from "@tanstack/react-router";
import { parseThreadKey, threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type {
  DesktopThreadNotification,
  DesktopThreadNotificationTarget,
} from "@t3tools/contracts/ipc";
import type { OrchestrationV2ThreadShell } from "@t3tools/contracts/orchestrationV2";
import { monitorHoldsWakeCompletion } from "@t3tools/shared/orchestrationV2PendingBackgroundWork";
import type { ClientSettings } from "@t3tools/contracts/settings";
import * as DateTime from "effect/DateTime";
import * as Option from "effect/Option";
import * as Atom from "effect/reactivity/Atom";
import type * as AtomRegistry from "effect/reactivity/AtomRegistry";
import {
  CircleAlertIcon,
  CircleCheckIcon,
  MessageCircleQuestionIcon,
  ShieldQuestionIcon,
} from "~/lib/icons";

import { useComposerDraftStore } from "../composerDraftStore";
import {
  getClientSettings,
  isClientSettingsHydrated,
  subscribeClientSettings,
  subscribeClientSettingsHydration,
} from "../hooks/useSettings";
import { resolveThreadOpenRoute } from "../lib/sideChatPane";
import { isWindowsPlatform, newMessageId, randomUUID } from "../lib/utils";
import { environmentBotsAtom } from "../state/botEntries";
import {
  environmentPresentations,
  environmentSummaries,
  environmentUnreachableAtom,
} from "../state/presentation";
import { serverEnvironment } from "../state/server";
import { environmentShell } from "../state/shell";
import { environmentThreadShells, threadEnvironment } from "../state/threads";
import { resolveActiveThreadRouteRef, resolveThreadRouteTarget } from "../threadRoutes";
import {
  hasDesktopNotifications,
  hasNotificationSound,
  playNotificationSound,
  setNotificationBadge,
  threadNotificationTag,
  unlockNotificationAudio,
} from "../threadNotifications";
import { resolveBackgroundThreadRequest } from "./backgroundThreadAnnouncement";
import {
  resolveThreadListStatus,
  type ThreadListStatus,
} from "@t3tools/client-runtime/state/thread-status";
import {
  createThreadNotificationGate,
  isSnoozedForNotification,
  type ThreadNotificationKind,
  type ThreadNotificationObservation,
} from "./ThreadNotificationCoordinator.logic";
import {
  botMessagePreview,
  botReplyNotifies,
  isUnattendedBotRun,
} from "@t3tools/shared/botNotifications";
import { botWaitingText } from "@t3tools/shared/botNotificationsCopy";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { BotNotificationCard } from "./bots/BotNotificationCard";
import { botNotificationIcon } from "./bots/botNotificationIcon";
import { isThreadPoppedOut, isThreadPopoutFocused, revealThreadPopout } from "../threadPopoutStore";
import { toastManager } from "./ui/toast";
import { hasUnseenPermissionDenial } from "@t3tools/client-runtime/state/thread-settled";
import { selectProjectGroupingSettings } from "@t3tools/client-runtime/state/project-grouping";
import {
  buildSidebarProjectSnapshots,
  resolveSidebarProjectScope,
} from "../sidebarProjectGrouping";
import { formatUpcomingTimestamp } from "../timestampFormat";
import { useUiStateStore } from "../uiStateStore";
import { selectActiveRightPanelSurface, useRightPanelStore } from "../rightPanelStore";
import { environmentProjects } from "../state/projects";
import { primaryEnvironmentIdAtom } from "../state/primaryEnvironment";

interface NotificationState extends ThreadNotificationObservation {
  readonly raw: OrchestrationV2ThreadShell;
  readonly subagentRequest: PendingSubagentRequest | null;
  readonly thread: EnvironmentThreadShell;
  readonly status: ThreadListStatus;
}

type ToastId = ReturnType<typeof toastManager.add>;
type AskingBot = Parameters<ReturnType<typeof createBotAsks>["answerInWords"]>[0];

/** A bot's notification: under its name and pet, replying into its chat. */
interface BotMessage extends Omit<BotAnnouncement, "openThreadId"> {
  readonly title: string;
  readonly body: string;
  /** The pet's still frame as a data URL, for the system notification. */
  readonly icon: string | null;
  /** What it asks, for its buttons and a typed reply. */
  readonly about: AskingBot;
  readonly petId: string;
  readonly sinceMs: number;
}

const BOT_BODY_MAX_LENGTH = 140;
// Long enough to read a few lines and start a reply; hovering or typing holds it open. One that
// asks something stays until it is answered.
const BOT_TOAST_TIMEOUT_MS = 12_000;
/** A shown notification; on Windows desktop it lives in the main process and has no events here. */
type PendingNotification = Pick<Notification, "close"> &
  Partial<Pick<Notification, "addEventListener">> & { nativeId?: string };

const RESTING_STATUSES: ReadonlySet<OrchestrationV2ThreadShell["status"]> = new Set([
  "idle",
  "completed",
  "failed",
  "interrupted",
  "cancelled",
  "rolled_back",
]);

/** No run is working or queued, and no background work holds the last run's completion. */
const isAtRest = (thread: OrchestrationV2ThreadShell) =>
  RESTING_STATUSES.has(thread.status) && (thread.pendingBackgroundTasks ?? []).length === 0;

/** Whether the row shows a run that ended after the one in the older row. A rollback shows an earlier one. */
const hasNewerResult = (older: OrchestrationV2ThreadShell, row: OrchestrationV2ThreadShell) =>
  row.latestRunId !== older.latestRunId &&
  (row.latestRunCompletedAt?.epochMilliseconds ?? -Infinity) >
    (older.latestRunCompletedAt?.epochMilliseconds ?? -Infinity);

/** Stands in for a resting side chat's prior state once a newer result lands. */
const NOTHING_ANNOUNCED: ThreadNotificationObservation = {
  attention: null,
  requestId: null,
  settled: false,
  completedAt: null,
  backgroundWake: false,
};

interface WatchedEnvironment {
  unsubscribe: () => void;
  previous: Map<ThreadId, NotificationState>;
  /** Side chats at rest since first seen. Their rows stay underived until a new run shows. */
  readonly restingSideChats: Map<ThreadId, OrchestrationV2ThreadShell>;
  reconnecting: boolean;
  readonly gate: ReturnType<typeof createThreadNotificationGate<ThreadId>>;
}

/**
 * Turns thread status transitions in every connected environment into sounds, in-app toasts,
 * and desktop notifications, and keeps the dock badge in step with the unread ones.
 */
export function startThreadNotifications(
  registry: AtomRegistry.AtomRegistry,
  router: AnyRouter,
): () => void {
  const pending = new Map<
    string,
    {
      environmentId: EnvironmentId;
      threadId: ThreadId;
      notification: PendingNotification;
      visitedAtMs: number;
    }
  >();
  const badged = new Set<string>();
  const desktop = window.desktopBridge;
  const macDesktop = desktop?.getClientPlatform() === "darwin";
  // Shown by the desktop itself for inline Reply and Open, which only macOS offers.
  const nativeBotNotifications =
    desktop?.showNotification !== undefined && macDesktop ? desktop : null;
  const nativeTargets = new Map<string, { thread: EnvironmentThreadShell; about: AskingBot }>();
  const watched = new Map<EnvironmentId, WatchedEnvironment>();
  const windowsDesktop = window.desktopBridge?.getClientPlatform() === "win32";
  const nativeNotifications = windowsDesktop
    ? window.desktopBridge?.threadNotifications
    : undefined;
  let notificationSequence = 0;
  let excludedEnvironmentIds: ReadonlySet<EnvironmentId> = new Set();
  let scopedProjectKeys: ReadonlySet<string> | null = null;
  const inSidebarScope = (
    environmentId: EnvironmentId,
    thread: Pick<EnvironmentThreadShell, "projectId">,
  ) =>
    !excludedEnvironmentIds.has(environmentId) &&
    (scopedProjectKeys === null || scopedProjectKeys.has(`${environmentId}:${thread.projectId}`));

  // A draft keeps its route after its first message makes it a thread.
  const activeThread = () => {
    const target = resolveThreadRouteTarget(router.state.matches.at(-1)?.params ?? {});
    const draft =
      target?.kind === "draft"
        ? useComposerDraftStore.getState().getDraftSession(target.draftId)
        : null;
    return resolveActiveThreadRouteRef(target, draft);
  };
  // The routed thread and a chat open beside it in its right panel. The main window shows only a
  // placeholder for a popped-out thread.
  const threadsOnScreen = (): ReadonlyArray<ScopedThreadRef> => {
    const active = activeThread();
    if (active === null || isThreadPoppedOut(active)) return [];
    const surface = selectActiveRightPanelSurface(
      useRightPanelStore.getState().byThreadKey,
      active,
    );
    const beside =
      surface?.kind === "thread"
        ? { environmentId: active.environmentId, threadId: surface.threadId }
        : surface?.kind === "linked-thread"
          ? { environmentId: surface.environmentId, threadId: surface.threadId }
          : null;
    return beside === null || isThreadPoppedOut(beside) ? [active] : [active, beside];
  };
  const visitedAtMs = (thread: EnvironmentThreadShell) =>
    thread.lastVisitedAt ? Date.parse(thread.lastVisitedAt) : Number.NEGATIVE_INFINITY;
  const forgetNotification = (tag: string, notification: PendingNotification) => {
    if (pending.get(tag)?.notification !== notification) return;
    pending.delete(tag);
    if (badged.delete(tag)) setNotificationBadge(badged.size);
  };
  const trackNotification = (
    {
      tag,
      environmentId,
      threadId,
      visitedAtMs,
    }: Pick<DesktopThreadNotification, "tag" | "environmentId" | "threadId" | "visitedAtMs">,
    notification: PendingNotification,
    restoring = false,
  ) => {
    pending.get(tag)?.notification.close();
    pending.set(tag, {
      environmentId,
      threadId,
      notification,
      visitedAtMs: visitedAtMs ?? Number.NEGATIVE_INFINITY,
    });
    badged.add(tag);
    if (!restoring) setNotificationBadge(badged.size);
    if (macDesktop) {
      notification.addEventListener?.("close", () => forgetNotification(tag, notification));
    }
  };
  const closeVisitedPending = (environmentId: EnvironmentId, thread: EnvironmentThreadShell) => {
    const tag = threadNotificationTag(environmentId, thread.id);
    const entry = pending.get(tag);
    if (entry === undefined || !(visitedAtMs(thread) > entry.visitedAtMs)) return;
    // Refocusing the already-open thread also marks it visited.
    if (macDesktop) {
      const key = threadKey(entry);
      if (
        (document.hasFocus() && threadsOnScreen().some((shown) => threadKey(shown) === key)) ||
        isThreadPopoutFocused(entry)
      )
        return;
    }
    entry.notification.close();
    forgetNotification(tag, entry.notification);
  };
  // Toast ids by thread key, so hiding or opening a thread, or removing its environment, closes them.
  const openToasts = new Map<string, Array<ToastId>>();
  const forgetToast = (key: string, toastId: ToastId) => {
    const remaining = (openToasts.get(key) ?? []).filter((id) => id !== toastId);
    if (remaining.length === 0) openToasts.delete(key);
    else openToasts.set(key, remaining);
  };
  const closeToasts = (shouldClose: (key: string, toastId: ToastId) => boolean) => {
    for (const [key, toastIds] of openToasts) {
      for (const toastId of toastIds) {
        if (!shouldClose(key, toastId)) continue;
        toastManager.close(toastId);
        forgetToast(key, toastId);
      }
    }
  };
  const askingToasts = new Map<
    ToastId,
    { readonly message: BotMessage; readonly stop: () => void }
  >();
  const botAsks = createBotAsks({
    registry,
    environmentBotsAtom,
    threadShellAtom: environmentThreadShells.quietThreadShellAtom,
    okCardsAtom: serverEnvironment.botOkCards,
    serverConfigAtom: serverEnvironment.configValueAtom,
    connectionPhaseAtom: environmentPresentations.connectionPhaseAtom,
    commands: {
      answerBotOk: serverEnvironment.answerBotOk,
      retryBotRun: serverEnvironment.retryBotRun,
      respondToApproval: threadEnvironment.respondToApproval,
      respondToUserInput: threadEnvironment.respondToUserInput,
    },
    formatTime: (at, resolve) =>
      formatUpcomingTimestamp(
        at,
        getClientSettings().timestampFormat,
        undefined,
        undefined,
        resolve,
      ),
  });
  /** Whether a new notice takes the place of one still showing. */
  const givesWay = (toastId: ToastId, next: BotMessage | undefined) => {
    const asked = askingToasts.get(toastId)?.message;
    // A session asks one thing at a time; a bot's own chat can hold several cards.
    return (
      asked === undefined ||
      (asked.askedIn !== null &&
        next?.askedIn != null &&
        asked.ask?.kind !== "card" &&
        next.ask?.kind !== "card" &&
        threadKey(asked.askedIn) === threadKey(next.askedIn))
    );
  };
  const closeMatchingNotifications = (shouldClose: (key: string) => boolean) => {
    closeToasts(shouldClose);
    const count = badged.size;
    for (const [tag, entry] of pending) {
      if (!shouldClose(threadKey(entry))) continue;
      entry.notification.close();
      pending.delete(tag);
      badged.delete(tag);
    }
    if (count !== badged.size) setNotificationBadge(badged.size);
  };
  const closeOpenedThreadNotifications = () => {
    const shown = threadsOnScreen();
    const opened = new Set(shown.map(threadKey));
    closeToasts((key) => opened.has(key));
    if (!macDesktop) return;
    for (const { environmentId, threadId } of shown) {
      const tag = threadNotificationTag(environmentId, threadId);
      const entry = pending.get(tag);
      if (entry && !badged.has(tag)) {
        entry.notification.close();
        forgetNotification(tag, entry.notification);
      }
    }
  };
  // A notification shown before the tag filter turned on must not stay on screen. While hiding,
  // one whose thread left the live list (archived) cannot be judged, so it closes too.
  const closeHiddenPending = () => {
    const hidden = registry.get(environmentThreadShells.hiddenThreadKeysAtom);
    const live = registry.get(environmentThreadShells.anyEnvironmentHidingAtom)
      ? new Set(registry.get(environmentThreadShells.threadRefsAtom).map(threadKey))
      : null;
    const shouldClose = (key: string) => {
      if (hidden.has(key)) return true;
      const ref = parseThreadKey(key);
      if (excludedEnvironmentIds.has(ref.environmentId)) return true;
      const entry = watched.get(ref.environmentId);
      // Restored Windows notifications can precede both discovery and the first live snapshot.
      if (nativeNotifications && (!entry || entry.reconnecting)) return false;
      const thread =
        entry?.previous.get(ref.threadId)?.thread ?? entry?.restingSideChats.get(ref.threadId);
      return (
        (live !== null && !live.has(key)) ||
        (scopedProjectKeys !== null && (!thread || !inSidebarScope(ref.environmentId, thread)))
      );
    };
    closeMatchingNotifications(shouldClose);
  };
  const clearBadge = () => {
    badged.clear();
    setNotificationBadge(0);
  };
  const clearPending = () => {
    for (const { notification } of pending.values()) notification.close();
    pending.clear();
    clearBadge();
  };
  // macOS can focus T3 before Notification Center finishes delivery. Withdrawing then
  // leaves an empty banner with no click target. Let the user open or dismiss it.
  const clearOnFocus = macDesktop ? clearBadge : clearPending;
  const openNotification = (
    { environmentId, threadId, sideChatParentId }: Omit<DesktopThreadNotificationTarget, "id">,
    focusBrowser: boolean,
  ) => {
    const threadRef = { environmentId, threadId };
    if (revealThreadPopout(threadRef)) return;
    if (focusBrowser) window.focus();
    void window.desktopBridge?.revealWindow().catch(() => undefined);
    const entry = watched.get(environmentId);
    // A notification can launch the app before this environment connects.
    const thread =
      entry?.previous.get(threadId)?.thread ??
      entry?.restingSideChats.get(threadId) ??
      (sideChatParentId ? { lineage: { sideChat: true, parentThreadId: sideChatParentId } } : null);
    void router.navigate({
      to: "/$environmentId/$threadId",
      params: resolveThreadOpenRoute(threadRef, thread, false),
    });
  };
  const presentBrowserNotification = (
    input: Omit<DesktopThreadNotification, "id">,
    icon: string | null = null,
  ) => {
    if (typeof Notification === "undefined" || Notification.permission !== "granted") return;
    const { tag } = input;
    try {
      const notification = new Notification(input.title, {
        body: input.body,
        ...(icon === null ? {} : { icon }),
        // Closing the previous banner must not withdraw its replacement with the same native ID.
        tag:
          isWindowsPlatform(navigator.platform) || macDesktop
            ? `${tag}-${(notificationSequence += 1)}`
            : tag,
        silent: true,
        // Electron on Windows drops clicks after a toast moves into Notification Center.
        requireInteraction: input.completion && windowsDesktop,
      });
      trackNotification(input, notification);
      notification.addEventListener("click", () => {
        notification.close();
        forgetNotification(tag, notification);
        openNotification(input, true);
      });
    } catch {
      // Some browsers expose Notification but reject desktop presentation.
    }
  };
  const fallback = (input: DesktopThreadNotification) => {
    const current = pending.get(input.tag)?.notification;
    if (current?.nativeId !== input.id) return;
    presentBrowserNotification(input);
    forgetNotification(input.tag, current);
  };
  const nativeHandle = (nativeId: string) => ({
    nativeId,
    close: () => {
      void nativeNotifications?.close(nativeId).catch(() => undefined);
    },
  });
  const stopNativeEvents = nativeNotifications?.onEvent((event) => {
    if (event.type === "failed") return fallback(event.notification);
    if (event.type === "restore") {
      const hydrated = isClientSettingsHydrated();
      const disabled = hydrated && !hasDesktopNotifications(getClientSettings().notificationMode);
      for (const input of event.notifications) {
        if (pending.has(input.tag)) continue;
        const notification = nativeHandle(input.id);
        if (disabled) {
          notification.close();
          continue;
        }
        trackNotification(input, notification, true);
      }
      if (!hydrated) return;
      pruneRemovedEnvironments();
      for (const [id, entry] of watched) {
        if (!entry.reconnecting) reconcileNativeNotifications(id, entry);
      }
      closeHiddenPending();
      setNotificationBadge(badged.size);
      return;
    }
    const { id, environmentId, threadId } = event.target;
    const tag = threadNotificationTag(environmentId, threadId);
    const entry = pending.get(tag);
    if (entry?.notification.nativeId === id) forgetNotification(tag, entry.notification);
    openNotification(event.target, false);
  });

  const threadRefOf = (thread: EnvironmentThreadShell): ScopedThreadRef => ({
    environmentId: thread.environmentId,
    threadId: thread.id,
  });
  const navigateToThread = (thread: EnvironmentThreadShell) =>
    void router.navigate({
      to: "/$environmentId/$threadId",
      params: resolveThreadOpenRoute(threadRefOf(thread), thread, false),
    });
  const openThread = (thread: EnvironmentThreadShell) => {
    if (revealThreadPopout(threadRefOf(thread))) return;
    window.focus();
    void window.desktopBridge?.revealWindow().catch(() => undefined);
    navigateToThread(thread);
  };

  // A reply typed into a notice: the answer to the question it asks, else a message queued behind
  // whatever the bot is doing.
  const sendBotReply = async (about: AskingBot, text: string) => {
    if (await botAsks.answerInWords(about, text)) return;
    const { environmentId, botThreadId: threadId } = about;
    const raw = watched.get(environmentId)?.previous.get(threadId)?.raw;
    if (raw === undefined) return;
    const result = await runAtomCommand(
      registry,
      threadEnvironment.startTurn,
      {
        environmentId,
        input: {
          threadId,
          message: { messageId: newMessageId(), role: "user", text, attachments: [] },
          runtimeMode: raw.runtimeMode,
          interactionMode: raw.interactionMode,
          dispatchMode: "queue",
        },
      },
      { label: "bot notification reply", reportFailure: false, reportDefect: false },
    );
    if (result._tag === "Failure") {
      const m = await getMessages();
      toastManager.add({ type: "error", title: m(msg("Couldn't send your reply")) });
    }
  };

  const present = (
    environmentId: EnvironmentId,
    state: NotificationState,
    kind: ThreadNotificationKind,
    m: MessageResolver,
    message?: BotMessage,
  ) => {
    const { thread, status } = state;
    if (
      !inSidebarScope(environmentId, thread) ||
      registry
        .get(environmentThreadShells.hiddenThreadKeysAtom)
        .has(threadKey({ environmentId, threadId: thread.id }))
    )
      return;
    const { notificationMode, inAppNotificationsEnabled, notificationsOnlyWhenNeeded } =
      getClientSettings();
    // Only when needed quiets sounds and system notifications for finished turns; toasts are their own setting.
    const mode =
      kind === "completion" &&
      !resolveThreadAlertKinds(notificationsOnlyWhenNeeded).notifyOnCompletion
        ? "off"
        : notificationMode;
    const title =
      message !== undefined
        ? message.title
        : kind === "completion"
          ? m(msg("Thread completed"))
          : status === "approval"
            ? m(msg("Approval needed"))
            : status === "limited"
              ? m(msg("Usage limit reached"))
              : status === "failed"
                ? m(msg("Thread failed"))
                : status === "request"
                  ? m(msg("Guest request"))
                  : m(msg("Input needed"));
    const body = message?.body ?? thread.title;
    if (hasNotificationSound(mode)) {
      void playNotificationSound(kind, () =>
        hasNotificationSound(getClientSettings().notificationMode),
      );
    }
    const threadRef = { environmentId, threadId: thread.id };
    const aboutKeys = (message?.threads ?? [threadRef]).map(threadKey);
    // A thread watched in its own focused window needs no toast or OS notification.
    if (isThreadPopoutFocused(threadRef)) return;
    if (
      inAppNotificationsEnabled &&
      document.visibilityState === "visible" &&
      document.hasFocus() &&
      !threadsOnScreen().some((shown) => aboutKeys.includes(threadKey(shown)))
    ) {
      // News gives way to the newest; what asks something waits for its answer.
      closeToasts((_key, toastId) => givesWay(toastId, message));
      // It stays until answered, if this client can tell when that is.
      const stays =
        message?.needsYou === true &&
        botAsks.stillAsks((atom) => registry.get(atom), message.about) === true;
      const forget = (toastId: ToastId) => {
        for (const key of aboutKeys) forgetToast(key, toastId);
        askingToasts.get(toastId)?.stop();
        askingToasts.delete(toastId);
      };
      const openFromToast = (toastId: ToastId) => {
        toastManager.close(toastId);
        if (revealThreadPopout(threadRef)) return;
        navigateToThread(thread);
      };
      const toastId: ToastId =
        message !== undefined
          ? toastManager.add({
              onRemove: (): void => forget(toastId),
              type: message.needsYou ? "warning" : "success",
              title,
              description: body,
              timeout: stays ? 0 : BOT_TOAST_TIMEOUT_MS,
              data: {
                content: (
                  <BotNotificationCard
                    environmentId={environmentId}
                    botThreadId={message.about.botThreadId}
                    name={message.title}
                    petId={message.petId}
                    notice={message.notice}
                    offeredAtom={Atom.make((get) => botAsks.offered(get, message.about))}
                    sinceMs={message.sinceMs}
                    needsYou={message.needsYou}
                    onAnswer={async (ask, answer) => {
                      if (await botAsks.answerAsk(ask, answer)) {
                        toastManager.close(toastId);
                        return;
                      }
                      toastManager.add({
                        type: "error",
                        title:
                          ask.kind === "retry"
                            ? m(msg("Could not run it again"))
                            : m(msg("Could not answer")),
                      });
                    }}
                    onOpen={() => openFromToast(toastId)}
                    onReply={(text) => {
                      toastManager.close(toastId);
                      void sendBotReply(message.about, text);
                    }}
                  />
                ),
              },
            })
          : toastManager.add({
              onRemove: (): void => forget(toastId),
              type: kind === "completion" ? "success" : status === "failed" ? "error" : "warning",
              title,
              description: body,
              data: {
                hideCopyButton: true,
                leadingIcon:
                  kind === "completion" ? (
                    <CircleCheckIcon aria-hidden className="size-4 text-success-foreground" />
                  ) : status === "approval" ? (
                    <ShieldQuestionIcon aria-hidden className="size-4 text-warning-foreground" />
                  ) : status === "limited" ? (
                    <CircleAlertIcon aria-hidden className="size-4 text-warning-foreground" />
                  ) : status === "failed" ? (
                    <CircleAlertIcon aria-hidden className="size-4 text-destructive-foreground" />
                  ) : (
                    <MessageCircleQuestionIcon
                      aria-hidden
                      className="size-4 text-info-foreground"
                    />
                  ),
              },
              actionProps: {
                children: m(msg("Open thread")),
                onClick: () => openFromToast(toastId),
              },
            });
      // Opening any thread the toast is about closes it.
      for (const key of aboutKeys) openToasts.set(key, [...(openToasts.get(key) ?? []), toastId]);
      if (message !== undefined && stays) {
        askingToasts.set(toastId, {
          message,
          stop: registry.subscribe(
            Atom.make((get) => botAsks.stillAsks(get, message.about)),
            (waits) => {
              if (!waits) toastManager.close(toastId);
            },
          ),
        });
      }
      return;
    }
    if (
      !hasDesktopNotifications(mode) ||
      (document.visibilityState === "visible" && document.hasFocus())
    )
      return;
    const input = {
      tag: threadNotificationTag(environmentId, thread.id),
      environmentId,
      threadId: thread.id,
      sideChatParentId: thread.lineage.sideChat ? thread.lineage.parentThreadId : null,
      title,
      body,
      visitedAtMs: thread.lastVisitedAt ? visitedAtMs(thread) : null,
      completion: kind === "completion",
    };
    if (message !== undefined && nativeBotNotifications !== null) {
      const id = `${input.tag}-${(notificationSequence += 1)}`;
      nativeTargets.set(id, { thread, about: message.about });
      void nativeBotNotifications
        .showNotification?.({
          id,
          title,
          body,
          icon: message.icon,
          replyLabel: m(msg({ context: "verb, answers a message" })`Reply`),
          openLabel: m(msg({ context: "verb, opens a thread" })`Open`),
        })
        .catch(() => nativeTargets.delete(id));
      trackNotification(input, {
        close: () => {
          nativeTargets.delete(id);
          void nativeBotNotifications.closeNotification?.(id).catch(() => undefined);
        },
      });
      return;
    }
    if (!nativeNotifications) return presentBrowserNotification(input, message?.icon ?? null);
    const native = { ...input, id: randomUUID(), body: input.body.slice(0, 1024) };
    trackNotification(native, nativeHandle(native.id));
    void nativeNotifications
      .show(native)
      .then((accepted) => {
        if (!accepted) fallback(native);
      })
      .catch(() => fallback(native));
  };

  const botsForEnvironment = (environmentId: EnvironmentId): ReadonlyMap<ThreadId, Bot> =>
    new Map(
      registry
        .get(environmentBotsAtom)
        .flatMap((entry) =>
          entry.environmentId === environmentId ? [[entry.bot.threadId, entry.bot] as const] : [],
        ),
    );

  const botFor = (environmentId: EnvironmentId, threadId: ThreadId) =>
    registry
      .get(environmentBotsAtom)
      .find((entry) => entry.environmentId === environmentId && entry.bot.threadId === threadId)
      ?.bot;

  const presentBot = async (
    environmentId: EnvironmentId,
    bot: Bot,
    target: NotificationState,
    kind: ThreadNotificationKind,
    m: MessageResolver,
    news: Omit<BotAnnouncement, "openThreadId">,
  ) => {
    const own = watched.get(environmentId)?.previous.get(bot.threadId) ?? target;
    const requestedAt = own.raw.latestRunRequestedAt;
    const sinceMs = requestedAt == null ? 0 : DateTime.toEpochMillis(requestedAt);
    const icon = await botNotificationIcon(bot.pet);
    const about = { ...news, environmentId, botThreadId: bot.threadId };
    const { detail } = botAsks.offered((atom) => registry.get(atom), about);
    const said = news.notice ?? latestReply(bot, sinceMs) ?? own.thread.title;
    present(environmentId, target, kind, m, {
      ...news,
      title: bot.name,
      body: detail === null ? said : `${said}\n${botMessagePreview(detail, BOT_BODY_MAX_LENGTH)}`,
      icon,
      about,
      petId: bot.pet,
      sinceMs,
    });
  };

  /** What the bot said since `sinceMs`, as its system notification shows it. */
  const latestReply = (bot: Bot, sinceMs: number) =>
    bot.lastReply !== undefined && Date.parse(bot.lastReply.at) >= sinceMs
      ? botMessagePreview(bot.lastReply.text, BOT_BODY_MAX_LENGTH)
      : null;

  const presentBotNews = (
    environmentId: EnvironmentId,
    bot: Bot,
    { openThreadId, ...news }: BotAnnouncement,
    m: MessageResolver,
  ) => {
    const states = watched.get(environmentId)?.previous;
    const own = states?.get(bot.threadId);
    if (own === undefined || own.thread.archivedAt !== null) return;
    if (!news.needsYou && isSnoozedForNotification(own.thread, own.completedAt, Date.now())) return;
    // The waiting session opens, and its tag replaces the session's own alert for the request.
    const target = states?.get(openThreadId) ?? own;
    void presentBot(environmentId, bot, target, news.needsYou ? "input" : "completion", m, news);
  };

  // Each bot as last seen, by `environmentId:botId`.
  const seenBots = new Map<string, { readonly bot: Bot; readonly memory: BotNoticeMemory }>();
  const observeBots = (entries: Atom.Type<typeof environmentBotsAtom>, m: MessageResolver) => {
    const now = DateTime.formatIso(DateTime.nowUnsafe());
    const listed = new Set<string>();
    for (const entry of entries) {
      const { environmentId, bot } = entry;
      const key = `${environmentId}:${bot.id}`;
      listed.add(key);
      const last = seenBots.get(key);
      if (last?.bot === bot) continue;
      // Without its shell: `observeThreads` announces what happens in its own chat.
      const { memory, announcement } = observeBotForNotice(last?.memory, environmentId, bot, null, {
        now,
        failureWords: (failure) => botAsks.failureWords(entry, failure, m),
        resolve: m,
      });
      seenBots.set(key, { bot, memory });
      if (announcement !== null) presentBotNews(environmentId, bot, announcement, m);
    }
    for (const key of seenBots.keys()) if (!listed.has(key)) seenBots.delete(key);
  };

  function reconcileNativeNotifications(environmentId: EnvironmentId, entry: WatchedEnvironment) {
    for (const [tag, item] of pending) {
      if (!item.notification.nativeId || item.environmentId !== environmentId) continue;
      const raw =
        entry.previous.get(item.threadId)?.raw ?? entry.restingSideChats.get(item.threadId);
      if (
        raw &&
        !raw.archivedAt &&
        inSidebarScope(environmentId, raw) &&
        (raw.lastVisitedAt?.epochMilliseconds ?? -Infinity) <= item.visitedAtMs
      )
        continue;
      item.notification.close();
      forgetNotification(tag, item.notification);
    }
  }

  const observeThreads = (
    environmentId: EnvironmentId,
    entry: WatchedEnvironment,
    threads: ReadonlyArray<OrchestrationV2ThreadShell>,
  ) => {
    const previous = entry.previous;
    const next = new Map<ThreadId, NotificationState>();
    // A parent here also hears of what its tasks on linked environments ask.
    const subagentRequests = registry.get(
      environmentThreadShells.pendingSubagentRequestsAtom(environmentId),
    );
    const delegatedUnderParent = registry.get(environmentThreadShells.delegatedUnderParentAtom);
    const bots = botsForEnvironment(environmentId);
    const changed: Array<[ThreadNotificationObservation | undefined, NotificationState]> = [];
    let restingCount = 0;
    for (const rawThread of threads) {
      const sideChat = rawThread.lineage.sideChat === true;
      if (
        !sideChat &&
        isShownUnderParent(
          { environmentId, threadId: rawThread.id },
          rawThread.lineage,
          delegatedUnderParent,
        )
      ) {
        continue;
      }
      const prior = previous.get(rawThread.id);
      let newResult = false;
      if (sideChat && prior === undefined) {
        const resting = entry.restingSideChats.get(rawThread.id);
        newResult = resting !== undefined && hasNewerResult(resting, rawThread);
        if (!newResult && isAtRest(rawThread)) {
          entry.restingSideChats.set(rawThread.id, rawThread);
          restingCount += 1;
          continue;
        }
        entry.restingSideChats.delete(rawThread.id);
      }
      const subagentRequest = subagentRequests.get(rawThread.id) ?? null;
      if (
        !entry.reconnecting &&
        prior?.raw === rawThread &&
        prior.subagentRequest === subagentRequest
      ) {
        next.set(rawThread.id, prior);
        continue;
      }
      const thread = presentThreadShell(environmentId, rawThread, subagentRequest);
      // A waiting guest must not hide a side chat's result, or answering them announces it again.
      let status = resolveThreadListStatus(
        sideChat ? { ...thread, pendingGuestMessageCount: 0 } : thread,
      );
      if (status === "ready" && thread.latestRun?.status === "failed") status = "failed";
      const bot = bots.get(rawThread.id);
      // A bot's run nobody asked for notifies only through its reply (see observeBots).
      const unattended = bot !== undefined && isUnattendedBotRun(bot, rawThread.latestRunId);
      const needsAttention =
        (status === "failed" && !unattended) ||
        status === "limited" ||
        // A side chat's requests notify through its parent.
        (!sideChat &&
          (status === "input" ||
            status === "action" ||
            status === "request" ||
            status === "approval"));
      const requestId = needsAttention ? resolveBackgroundThreadRequest(thread).requestId : null;
      // Queued messages become the latest run while a request stays pending, so a request
      // with an id is keyed by that id alone and announces once.
      const attention = !needsAttention
        ? null
        : requestId !== null
          ? `${status}:${requestId}`
          : `${thread.latestRun?.runId ?? ""}:${status}`;
      const completed = status === "ready" && thread.latestRun?.status === "completed";
      const settled =
        completed && (hasUnseenPermissionDenial(thread) || !monitorHoldsWakeCompletion(rawThread));
      const parsedCompletedAt = Date.parse(thread.latestRun?.completedAt ?? "");
      const completedAt = Number.isFinite(parsedCompletedAt) ? parsedCompletedAt : null;
      const state = {
        raw: rawThread,
        subagentRequest,
        thread,
        status,
        attention,
        requestId,
        settled,
        completedAt: settled ? completedAt : null,
        backgroundWake: rawThread.latestRunBackgroundWake === true,
      };
      next.set(thread.id, state);
      changed.push([newResult ? NOTHING_ANNOUNCED : prior, state]);
      closeVisitedPending(environmentId, thread);
    }
    if (entry.restingSideChats.size > restingCount) {
      const listed = new Set(threads.map((thread) => thread.id));
      for (const threadId of entry.restingSideChats.keys()) {
        if (!listed.has(threadId)) entry.restingSideChats.delete(threadId);
      }
    }
    entry.reconnecting = false;
    entry.previous = next;
    if (nativeNotifications) reconcileNativeNotifications(environmentId, entry);
    entry.gate.retain(new Set(next.keys()));
    const now = Date.now();
    for (const [prior, state] of changed) {
      const bot = bots.get(state.thread.id);
      entry.gate.observe(state.thread.id, prior, state, {
        archived: state.thread.archivedAt !== null,
        quiet:
          state.raw.latestRunStopRequested === true ||
          state.raw.latestRunQuiet === true ||
          !inSidebarScope(environmentId, state.thread) ||
          (bot !== undefined &&
            !botReplyNotifies(bot, {
              runId: state.raw.latestRunId,
              completedAtMs: state.completedAt,
            })),
        snoozed: isSnoozedForNotification(state.thread, state.completedAt, now),
      });
    }
  };

  const watchEnvironment = (environmentId: EnvironmentId): WatchedEnvironment => {
    const entry: WatchedEnvironment = {
      previous: new Map(),
      restingSideChats: new Map(),
      reconnecting: false,
      unsubscribe: () => {},
      gate: createThreadNotificationGate<ThreadId>((threadId, gateKind) => {
        const state = entry.previous.get(threadId);
        if (!state) return;
        // A run that ended on blocked tool calls alerts like a finished one, but asks for the user.
        const kind = hasUnseenPermissionDenial(state.thread) ? "input" : gateKind;
        void getMessages().then((m) => {
          if (watched.get(environmentId) !== entry) return;
          const current = entry.previous.get(threadId);
          if (!current || visitedAtMs(current.thread) > visitedAtMs(state.thread)) return;
          const bot = botFor(environmentId, threadId);
          // A bot's own thread speaks under its name: a request in its chat, or its reply to the user.
          const request =
            kind === "completion"
              ? null
              : state.status === "approval"
                ? "approval"
                : state.status === "input"
                  ? "question"
                  : undefined;
          if (bot === undefined || request === undefined) {
            present(environmentId, state, kind, m);
            return;
          }
          const chat = { environmentId, threadId };
          void presentBot(environmentId, bot, state, kind, m, {
            notice: request === null ? null : botWaitingText(request, m),
            detail: null,
            ask: null,
            needsYou: request !== null,
            request,
            askedIn: request === null ? null : chat,
            threads: [chat],
          });
        });
      }),
    };
    let threads: ReadonlyArray<OrchestrationV2ThreadShell> | null = null;
    const unsubscribeShell = registry.subscribe(
      environmentShell.stateValueAtom(environmentId),
      (shell) => {
        const nextThreads =
          shell.status === "live" && Option.isSome(shell.snapshot)
            ? shell.snapshot.value.threads
            : null;
        if (nextThreads !== null) {
          // Cursor and project events keep the thread snapshot. Requests and delegated
          // visibility are subscribed separately, so changes there still get observed.
          if (threads === nextThreads) return;
          threads = nextThreads;
          observeThreads(environmentId, entry, threads);
          return;
        }
        // Clear the comparison on disconnect so a reconnect observes even the same rows.
        threads = null;
        entry.reconnecting = true;
        entry.gate.pause();
      },
      { immediate: true },
    );
    const reobserve = () => {
      if (threads !== null) observeThreads(environmentId, entry, threads);
    };
    const unsubscribeRequests = registry.subscribe(
      environmentThreadShells.pendingSubagentRequestsAtom(environmentId),
      reobserve,
    );
    const unsubscribeDelegated = registry.subscribe(
      environmentThreadShells.delegatedUnderParentAtom,
      reobserve,
    );
    entry.unsubscribe = () => {
      unsubscribeShell();
      unsubscribeRequests();
      unsubscribeDelegated();
      entry.gate.clear();
    };
    return entry;
  };

  const syncEnvironments = () => {
    const { notificationMode, inAppNotificationsEnabled } = getClientSettings();
    const enabled = notificationMode !== "off" || inAppNotificationsEnabled;
    if (!enabled) closeToasts(() => true);
    const environmentIds = enabled ? registry.get(environmentSummaries.environmentIdsAtom) : [];
    const activeIds = new Set(environmentIds);
    for (const [environmentId, entry] of watched) {
      if (activeIds.has(environmentId)) continue;
      entry.unsubscribe();
      watched.delete(environmentId);
    }
    for (const environmentId of environmentIds) {
      if (!watched.has(environmentId)) watched.set(environmentId, watchEnvironment(environmentId));
    }
  };

  const pruneRemovedEnvironments = () => {
    const activeIds = new Set(registry.get(environmentSummaries.environmentIdsAtom));
    closeMatchingNotifications((key) => {
      const { environmentId } = parseThreadKey(key);
      if (activeIds.has(environmentId)) return false;
      return (
        !nativeNotifications ||
        watched.has(environmentId) ||
        registry.get(environmentUnreachableAtom(environmentId))
      );
    });
  };

  // Listeners that only exist for some notification modes, rebuilt when the mode changes.
  let appliedMode: ClientSettings["notificationMode"] | null = null;
  let stopModeListeners = () => {};
  const applyMode = () => {
    const nextMode = getClientSettings().notificationMode;
    if (nextMode === appliedMode) return;
    stopModeListeners();
    if (appliedMode !== null || !hasDesktopNotifications(nextMode)) clearPending();
    else setNotificationBadge(badged.size);
    appliedMode = nextMode;
    const stops: Array<() => void> = [];
    if (hasDesktopNotifications(nextMode)) {
      const unsubscribeBadgeClear = window.desktopBridge?.onNotificationBadgeClear(clearOnFocus);
      window.addEventListener("focus", clearOnFocus);
      stops.push(() => {
        unsubscribeBadgeClear?.();
        window.removeEventListener("focus", clearOnFocus);
        clearPending();
      });
    }
    if (hasNotificationSound(nextMode)) {
      // Electron's default autoplay policy needs no gesture, unlike browsers.
      if (window.desktopBridge) unlockNotificationAudio();
      document.addEventListener("pointerdown", unlockNotificationAudio);
      document.addEventListener("keydown", unlockNotificationAudio);
      stops.push(() => {
        document.removeEventListener("pointerdown", unlockNotificationAudio);
        document.removeEventListener("keydown", unlockNotificationAudio);
      });
    }
    stopModeListeners = () => {
      for (const stop of stops) stop();
    };
  };

  const syncSidebarScope = () => {
    const { sidebarExcludedEnvironmentIds, sidebarProjectScopeKeys } = useUiStateStore.getState();
    excludedEnvironmentIds = new Set(sidebarExcludedEnvironmentIds);
    const settings = selectProjectGroupingSettings(getClientSettings());
    const groups = buildSidebarProjectSnapshots(
      {
        projects: registry.get(environmentProjects.projectsAtom),
        settings,
        excludedEnvironmentIds,
        groupScratchProjects: true,
        primaryEnvironmentId: registry.get(primaryEnvironmentIdAtom),
        resolveEnvironmentLabel: () => null,
      },
      mSource,
    );
    const scope = resolveSidebarProjectScope({
      groups,
      keys: sidebarProjectScopeKeys,
      settings,
    });
    scopedProjectKeys = scope.scopedProjectKeys;
    closeHiddenPending();
  };
  const unsubscribeSidebarScope = useUiStateStore.subscribe((state, previous) => {
    if (
      state.sidebarProjectScopeKeys !== previous.sidebarProjectScopeKeys ||
      state.sidebarExcludedEnvironmentIds !== previous.sidebarExcludedEnvironmentIds
    ) {
      syncSidebarScope();
    }
  });
  const unsubscribeProjects = [
    registry.subscribe(environmentProjects.projectsAtom, syncSidebarScope),
    registry.subscribe(primaryEnvironmentIdAtom, syncSidebarScope),
  ];
  const onSettings = () => {
    // A failed read leaves the default mode off. Only saved settings can withdraw retained toasts.
    if (nativeNotifications && !isClientSettingsHydrated()) return;
    syncSidebarScope();
    applyMode();
    if (nativeNotifications && pending.size > 0) pruneRemovedEnvironments();
    syncEnvironments();
  };
  const unsubscribeSettings = subscribeClientSettings(onSettings);
  const unsubscribeHydration = nativeNotifications && subscribeClientSettingsHydration(onSettings);
  const unsubscribeEnvironmentIds = registry.subscribe(
    environmentSummaries.environmentIdsAtom,
    () => {
      pruneRemovedEnvironments();
      syncEnvironments();
    },
  );
  const unsubscribeHidden = [
    registry.subscribe(environmentThreadShells.hiddenThreadKeysAtom, closeHiddenPending),
    registry.subscribe(environmentThreadShells.anyEnvironmentHidingAtom, closeHiddenPending),
    registry.subscribe(environmentThreadShells.threadRefsAtom, closeHiddenPending),
  ];
  const unsubscribeRoute = router.subscribe("onResolved", closeOpenedThreadNotifications);
  const unsubscribeRightPanel = useRightPanelStore.subscribe((state, previous) => {
    if (state.byThreadKey !== previous.byThreadKey) closeOpenedThreadNotifications();
  });
  let stopped = false;
  const unsubscribeBots = registry.subscribe(
    environmentBotsAtom,
    (entries) =>
      void getMessages().then((m) => {
        if (!stopped) observeBots(entries, m);
      }),
    { immediate: true },
  );
  const unsubscribeNativeActions = nativeBotNotifications?.onNotificationAction?.((action) => {
    const target = nativeTargets.get(action.id);
    nativeTargets.delete(action.id);
    if (target === undefined) return;
    const { environmentId, id: threadId } = target.thread;
    const tag = threadNotificationTag(environmentId, threadId);
    const entry = pending.get(tag);
    if (entry !== undefined) forgetNotification(tag, entry.notification);
    if (action.kind === "open") {
      openThread(target.thread);
      return;
    }
    const text = action.text.trim();
    if (text !== "") void sendBotReply(target.about, text);
  });
  onSettings();

  void nativeNotifications?.setReady(true).catch(() => undefined);
  return () => {
    stopped = true;
    unsubscribeHydration?.();
    stopNativeEvents?.();
    void nativeNotifications?.setReady(false).catch(() => undefined);
    unsubscribeSettings();
    unsubscribeSidebarScope();
    for (const unsubscribe of unsubscribeProjects) unsubscribe();
    unsubscribeEnvironmentIds();
    for (const unsubscribe of unsubscribeHidden) unsubscribe();
    unsubscribeRoute();
    unsubscribeRightPanel();
    unsubscribeBots();
    unsubscribeNativeActions?.();
    for (const entry of watched.values()) entry.unsubscribe();
    watched.clear();
    stopModeListeners();
    closeToasts(() => true);
  };
}
