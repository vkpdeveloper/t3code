import { botChatExtras, botReplyChoicesShown } from "@t3tools/client-runtime/bot-chat";
import { visibleBotTurnItems } from "@t3tools/client-runtime/bots";
import { resolveThreadRequest } from "@t3tools/client-runtime/state/thread-status";
import { cutOffRun } from "@t3tools/client-runtime/state/thread-history-merge";
import { hasPendingMergeBack } from "@t3tools/client-runtime/state/thread-workflows";
import { useAtomMount, useAtomValue } from "@effect/atom-react";
import {
  resolveThreadWorkingStartedAt,
  type ThreadStructure,
  threadRuntimeCanArchive,
} from "@t3tools/client-runtime/state/models";
import {
  threadCanChangeProject,
  threadHandoffClosesComposer,
} from "@t3tools/client-runtime/state/peerLinks";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { scopedThreadKey } from "@t3tools/client-runtime/environment";
import {
  finishThreadMessageJump,
  pendingThreadMessageJump,
  subscribeThreadMessageJump,
  threadMessageJumpStep,
} from "@t3tools/client-runtime/thread-message-jump";
import { iosThreadMenuTitle } from "@t3tools/client-runtime/mobile-thread-title";
import { resolveProjectDisplayTitle } from "@t3tools/client-runtime/state/project-grouping";
import { scratchProjectDefaultLabel } from "@t3tools/client-runtime/state/scratch-project-title";
import {
  executeAtomQuery,
  isAtomCommandInterrupted,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  type EnvironmentProject,
  SYNCING_SHOW_DELAY_MS,
} from "@t3tools/client-runtime/state/shell";
import {
  backgroundWorkRefusedRunId,
  deriveProviderSubagentStatus,
  deriveRunlessWorkStartedAt,
  deriveThreadActivityRun,
  deriveThreadRuntime,
  deriveThreadStructureRuntime,
  formatModelSelectionEffort,
  isBackgroundWorkRefusal,
  threadRuntimeHasInterruptibleRun,
} from "@t3tools/client-runtime/state/thread-execution";
import {
  EMPTY_ENVIRONMENT_THREAD_STATE,
  threadErrorText,
} from "@t3tools/client-runtime/state/threads";
import { workspacePreparationRetryRunIds } from "@t3tools/client-runtime/state/turn-item-presentation";
import { resolveUserMessageGrouping } from "@t3tools/client-runtime/user-message";
import {
  buildThreadFeed,
  createThreadFeedCache,
  createWorkRowCopyCoordinator,
  type ThreadFeedCache,
  deriveThreadFeedPresentation,
  failedFeedRunIds,
  isContextCompactionActivityGroup,
  type ThreadFeedActivity,
  type ThreadFeedEntry,
  type ThreadFeedLatestRun,
  type WorkRowCopyCoordinator,
  feedHasEarlierTurn,
  threadFeedRunIsUnsettled,
  feedReplyIsInProgress,
  terminalAnswerIds,
  threadFeedEntryMatchesSource,
} from "@t3tools/client-runtime/work-log/thread-feed";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { MessageId, RunId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { ThreadGuestMessage } from "@t3tools/contracts/guestShare";
import { isProviderNativeSubagentThread } from "@t3tools/contracts/orchestrationV2";
import { isThreadMoveMessage } from "@t3tools/contracts/orchestratorMcp";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { imageMimeType } from "@t3tools/shared/image";
import { formatModelSlugName } from "@t3tools/shared/model";
import { voiceMessageDuration } from "@t3tools/shared/speech";
import { videoMimeType } from "@t3tools/shared/video";
import * as DateTime from "effect/DateTime";
import * as Option from "effect/Option";
import * as Atom from "effect/reactivity/Atom";
import { msg, part, plural } from "gt-i18n";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Platform } from "nitro-ui-core";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import {
  ListDataSource,
  List,
  type ListItem,
  type ListRenderers,
  Text,
  View,
} from "nitro-ui-renderer";
import { type MessageResolver, m as mNow, useLocale, useMessages } from "../../i18n/messages.ts";
import { useIsFocused } from "../../lib/screenState.ts";
import { reviewPrompt } from "../appStore/reviewPrompt.ts";
import {
  SplitInspector,
  type SplitInspectorConfig,
  useCanUseInspectorSheet,
  useCanUseSplitInspector,
  useOptionalSplitView,
} from "../../navigation/splitView.ts";
import type { DetailRoutes } from "../../routes.ts";
import { useDeviceSupportEnabled, useThreadDevicePreviewCount } from "../../state/device.ts";
import { orchestrationEnvironment } from "../../state/orchestration.ts";
import { usePromptSuggestion } from "./usePromptSuggestion.ts";
import { useCanMoveThreads } from "../../state/peerLinks.ts";
import { useServerBrowserEnabled, useThreadServerBrowserTabCount } from "../../state/preview.ts";
import {
  type EnvironmentBot,
  environmentBotKey,
  useBotForThread,
  useBotHiddenRuns,
} from "../../state/bots.ts";
import { useBotCare, useEndedBotSessions } from "../../state/botStatus.ts";
import { useBotThreadNotes } from "../../state/botTags.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { isScratchProject } from "@t3tools/client-runtime/state/projects";
import { preferencesAtom, readPreferences, savePreferences } from "../../state/preferences.ts";
import {
  readEnvironmentScope,
  serverEnvironment,
  useEnvironmentScope,
} from "../../state/server.ts";
import { shellEnvironment } from "../../state/shell.ts";
import { offlineEnvironmentIdsAtom } from "../../state/threadList.ts";
import { resumeThreadRun, stopThread, useThreadRunControls } from "../../state/threadRun.ts";
import {
  enqueueMessage,
  type OutgoingMessage,
  outgoingMessagesAtom,
  type PendingThreadMessage,
  retireSentMessages,
  threadPendingMessageAtom,
} from "../../state/threadOutbox.ts";
import {
  composerSettingsAtom,
  environmentProjects,
  environmentThreadDetails,
  environmentThreadShells,
  projectAtomOrNone,
  threadActiveAgentCountAtom,
  threadEnvironment,
  threadSendsInFlightAtom,
  threadStateAtom,
  unconfirmedEnvironmentAtom,
  visitThread,
  sendMessage,
} from "../../state/threads.ts";
import { environmentPresentations } from "../../state/environments.ts";
import { vcsEnvironment } from "../../state/vcs.ts";
import { notifyClipboardWriteStart, subscribeClipboardWriteStart } from "../../platform/native.ts";
import { useIOSChromePosture } from "../../ui/chromePosture.ts";
import { appearanceTypographyAtom } from "../../ui/fonts.ts";
import { KeyboardInset, type KeyboardInsetView } from "../../ui/KeyboardInset.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { useSafeArea } from "../../ui/safeArea.ts";
import { type Theme, useTheme } from "../../ui/theme.ts";
import {
  alert,
  confirm,
  copyText,
  isListScrolling,
  showAlert,
  waitForScrollIdle,
} from "../../ui/uikit.ts";
import { BrowserPreviewScreen, useOpenBrowserPreview } from "../browser/BrowserPreviewScreen.tsx";
import { LocalPreviewScreen } from "../browser/LocalPreviewScreen.tsx";
import { ThreadBrowserFloat } from "../browser/ThreadBrowserFloat.tsx";
import { DevicePreviewScreen } from "../devices/DevicePreviewScreen.tsx";
import { ThreadFilesInspectorPane } from "../files/FilesScreen.tsx";
import { useThreadWorkspace } from "../files/threadWorkspace.ts";
import { useHardwareKeyboardCommand } from "../keyboard/hardwareKeyboardCommands.ts";
import { prewarmMarkdown } from "../markdown/Markdown.tsx";
import { PendingReviewComments } from "../review/PendingReviewComments.tsx";
import { ThreadReviewScreen } from "../review/ThreadReviewScreen.tsx";
import { settingsTargetsAtom } from "../settings/EnvironmentPicker.tsx";
import { ThreadTerminalScreen } from "../terminal/ThreadTerminalScreen.tsx";
import { useThreadTerminalMenu } from "../terminal/useThreadTerminalMenu.ts";
import { ChildThreadApprovals } from "./ChildThreadApprovals.tsx";
import { ArtifactTemplateCard, renderArtifactTemplate } from "./ArtifactTemplateCard.tsx";
import {
  appendComposerTemplate,
  Composer,
  ComposerBackdrop,
  focusComposer,
  insertComposerCitation,
  useComposerQuoteLocked,
} from "./Composer.tsx";
import { useThreadContentInsets, useTimelineEmbedWidth } from "./embedWidth.ts";
import { GitOverviewScreen } from "./git/GitOverviewScreen.tsx";
import { useThreadGitMenu } from "./git/useThreadGitMenu.ts";
import { useThreadTitleMenu } from "./useThreadTitleMenu.ts";
import { LinkedThreadScreen } from "./LinkedThreadScreen.tsx";
import { threadLinkStep } from "./messageLinks.ts";
import { ProviderSubagentBar } from "./ProviderSubagentBar.tsx";
import { QueuedPill } from "./QueueSheet.tsx";
import { PendingApprovalCard } from "./RequestCards.tsx";
import { ThreadAgentsScreen, useThreadHasSubagents } from "./ThreadAgentsScreen.tsx";
import {
  ThreadInspectorPreviewContext,
  type ThreadInspectorPreviewTarget,
} from "./threadInspectorContext.ts";
import { BackgroundWorkLines } from "./ThreadBackgroundWorkScreen.tsx";
import { ThreadGoalLine } from "./ThreadGoalSheet.tsx";
import { ThreadRunStopLine, useThreadRunStop } from "./ThreadRunStopLine.tsx";
import { ThreadGuestShareBar, useThreadGuestShare } from "./ThreadGuestShareBar.tsx";
import { useCanShareWithGuest } from "./ThreadGuestShareScreen.tsx";
import { ThreadHandoffCard } from "./ThreadHandoffCard.tsx";
import {
  showThreadHostPressureNote,
  useThreadHostPressureNote,
} from "./ThreadHostPressureIcon.tsx";
import { PendingMergeBackRow } from "./ThreadHandoffRow.tsx";
import {
  ThreadLifecycleRow,
  type ThreadLifecycle,
  useThreadLifecycle,
} from "./ThreadLifecycleRow.tsx";
import { ThreadSideChatsRow } from "./ThreadSideChatsRow.tsx";
import { MissingWorkspaceCard } from "./ThreadWorkspaceSheet.tsx";
import { useCanMoveThreadWorkspace, useMissingWorkspace } from "./useThreadWorkspace.ts";
import {
  createRunFoldExpansionController,
  INITIAL_RUN_FOLD_EXPANSION_STATE,
  isRunFoldLoadFailed,
} from "./runFoldExpansion.ts";
import { threadStreamHaptics } from "./threadStreamHaptics.ts";
import {
  automationRowId,
  isAutomationMessage,
  LoadEarlier,
  PendingGuestMessageRow,
  type TimelineActions,
  TimelineContext,
  TimelineEntry,
  type TimelineRow,
} from "./Timeline.tsx";
import { type BotChat, BotChatContext, type BotChatMessage } from "../bots/botChatContext.ts";
import { BotChatExtra, type BotMessageRow, BotReplyRow, BotUserRow } from "../bots/BotChatRows.tsx";
import {
  type BotChatExtraRow,
  type BotChatRow,
  botChatMessages,
  deriveBotChatRows,
  isBotReply,
  newBotReplyCount,
  outgoingFeedEntry,
  withBotNotes,
} from "../bots/botChatFeed.ts";
import { alertBotFailure } from "../bots/botFailureAlert.ts";
import { useBotOkCards } from "../bots/botOkCards.ts";
import { useBotScreenActive } from "../bots/botPresence.ts";
import { useBotSessionStarts } from "../bots/BotSessionPills.tsx";
import { useBotShowWork } from "../bots/botShowWork.ts";
import { BotChatGreeting, BotThreadBar, useFollowClearedBotChat } from "../bots/BotThreadBar.tsx";
import { BotWaitingCardButton } from "../bots/BotWaitingCardButton.tsx";
import { useBotWatchMenu } from "../bots/botWatchMenu.ts";
import { markFlash, markRowEntering } from "../bots/sendFlight.ts";
import { createWaitingCards, type WaitingCards } from "../bots/waitingCards.ts";
import { UsageLimitRecoveryCard } from "./UsageLimitRecoveryCard.tsx";
import {
  syncWorktreeSetupDetails,
  useWorktreeSetup,
  WorktreePreparingHeader,
  WorktreeSetupCard,
  type WorktreeSetupCardProps,
  worktreeSetupHandedOff,
} from "./WorktreeSetupCard.tsx";
import { resolveWorktreeSetupAnchorIndex } from "./worktreeSetupState.ts";

// UIKit reuses a cell only for items of its type. One type per entry kind hands a scrolled-in
// message a cell that already holds a message tree, so React updates it instead of rebuilding
// every native view (markdown text views included) on the main thread.
const ENTRY_CELL_TYPES = [
  "user-message",
  "automation-message",
  "assistant-message",
  "run-fold",
  "thinking",
  "work-toggle",
  "activity-group",
  "sent-message",
  "embed",
  "entry",
] as const;
type EntryCellType = (typeof ENTRY_CELL_TYPES)[number];

interface JumpAnchor {
  readonly type: EntryCellType;
  readonly key: string;
  readonly alignment: number;
  readonly sourceId: MessageId;
  readonly lastUserMessageKey: string | undefined;
}

function entryCellType(entry: TimelineRow["entry"]): EntryCellType {
  switch (entry.type) {
    case "message":
      if (entry.message.role !== "user") return "assistant-message";
      return isAutomationMessage(entry.message) ? "automation-message" : "user-message";
    case "run-fold":
    case "thinking":
    case "work-toggle":
    case "activity-group":
    case "sent-message":
      return entry.type;
    case "viewed-images":
    case "html-render":
    case "home-widget":
    case "mcp-app":
      return "embed";
    default:
      return "entry";
  }
}

type Rows = { [Type in EntryCellType]: TimelineRow } & {
  history: {
    readonly loading: boolean;
    readonly error: string | null;
    readonly hasMore: boolean;
    readonly messagesOnly: boolean;
  };
  botReply: BotMessageRow;
  botUser: BotUserMessageRow;
  /** With the flash a jump gave it, or 0. */
  botExtra: { readonly row: BotChatExtraRow; readonly flash: number };
  worktreeSetup: { readonly setup: WorktreeSetupCardProps | null; readonly chipCarried: boolean };
  pendingGuest: { readonly guestName: string; readonly message: ThreadGuestMessage };
  mergeBack: null;
  lifecycle: { readonly threadRef: ScopedThreadRef; readonly lifecycle: ThreadLifecycle };
};

const renderEntry = ({ item }: { readonly item: { readonly data: TimelineRow } }) => (
  <TimelineEntry row={item.data} />
);

const sameActivity = (left: ThreadFeedActivity, right: ThreadFeedActivity) => {
  const keys = Object.keys(left) as Array<keyof ThreadFeedActivity>;
  return keys.length === Object.keys(right).length && keys.every((key) => left[key] === right[key]);
};

// The feed copies every call of an open group when one of them changes.
const sameEntry = (left: ThreadFeedEntry, right: ThreadFeedEntry) => {
  if (left === right) return true;
  if (left.type !== "activity-group" || right.type !== "activity-group") return false;
  const [before] = left.activities;
  const [after] = right.activities;
  return (
    before?.groupedToolDetail === true &&
    after !== undefined &&
    left.activities.length === 1 &&
    right.activities.length === 1 &&
    left.continuesWorkLog === right.continuesWorkLog &&
    sameActivity(before, after)
  );
};

const sameEntryRow = (
  left: { readonly data: TimelineRow },
  right: { readonly data: TimelineRow },
) =>
  sameEntry(left.data.entry, right.data.entry) &&
  left.data.showAssistantMeta === right.data.showAssistantMeta &&
  left.data.continuesSteer === right.data.continuesSteer &&
  left.data.compactionActive === right.data.compactionActive &&
  left.data.foldLoadFailed === right.data.foldLoadFailed &&
  left.data.worktreeSetupFold?.snapshot === right.data.worktreeSetupFold?.snapshot &&
  left.data.worktreeSetupFold?.turnStarted === right.data.worktreeSetupFold?.turnStarted &&
  left.data.dimmed === right.data.dimmed &&
  sameIds(left.data.expandedRowIds, right.data.expandedRowIds);

const sameHistoryRow = (
  left: { readonly data: Rows["history"] },
  right: { readonly data: Rows["history"] },
) =>
  left.data.loading === right.data.loading &&
  left.data.error === right.data.error &&
  left.data.hasMore === right.data.hasMore &&
  left.data.messagesOnly === right.data.messagesOnly;

const sameBotMessageRow = (
  left: { readonly data: BotMessageRow },
  right: { readonly data: BotMessageRow },
) =>
  left.data.entry === right.data.entry &&
  left.data.groupedWithPrevious === right.data.groupedWithPrevious &&
  left.data.groupedWithNext === right.data.groupedWithNext &&
  left.data.expanded === right.data.expanded &&
  left.data.flash === right.data.flash &&
  left.data.outgoing === right.data.outgoing;

// These rows are few and small, and most hold objects derived again with every update.
const sameBotExtraRow = (
  left: { readonly data: Rows["botExtra"] },
  right: { readonly data: Rows["botExtra"] },
) => left.data === right.data || JSON.stringify(left.data) === JSON.stringify(right.data);

function sameRow(previous: ListItem<Rows>, item: ListItem<Rows>): boolean {
  if (previous.type !== item.type || previous.key !== item.key) return false;
  if (previous.type === "history" && item.type === "history") return sameHistoryRow(previous, item);
  if (previous.type === "worktreeSetup" && item.type === "worktreeSetup") {
    return sameWorktreeSetupRow(previous, item);
  }
  if (previous.type === "pendingGuest" && item.type === "pendingGuest") {
    return samePendingGuestRow(previous, item);
  }
  if (previous.type === "mergeBack") return true;
  if (previous.type === "lifecycle" && item.type === "lifecycle") {
    return previous.data.lifecycle === item.data.lifecycle;
  }
  if (previous.type === "botReply" && item.type === "botReply") {
    return sameBotMessageRow(previous, item);
  }
  if (previous.type === "botUser" && item.type === "botUser") {
    return sameBotMessageRow(previous, item);
  }
  if (previous.type === "botExtra" && item.type === "botExtra") {
    return sameBotExtraRow(previous, item);
  }
  return isEntryItem(previous) && isEntryItem(item) && sameEntryRow(previous, item);
}

type EntryItem = Extract<ListItem<Rows>, { readonly type: EntryCellType }>;
const entryCellTypes: ReadonlySet<string> = new Set(ENTRY_CELL_TYPES);
const isEntryItem = (item: ListItem<Rows>): item is EntryItem => entryCellTypes.has(item.type);

const sameWorktreeSetupRow = (
  left: { readonly data: Rows["worktreeSetup"] },
  right: { readonly data: Rows["worktreeSetup"] },
) =>
  left.data.setup?.snapshot === right.data.setup?.snapshot &&
  left.data.setup?.turnStarted === right.data.setup?.turnStarted &&
  left.data.chipCarried === right.data.chipCarried;

const samePendingGuestRow = (
  left: { readonly data: Rows["pendingGuest"] },
  right: { readonly data: Rows["pendingGuest"] },
) => left.data.guestName === right.data.guestName && left.data.message === right.data.message;

const renderers = {
  ...(Object.fromEntries(ENTRY_CELL_TYPES.map((type) => [type, renderEntry])) as Record<
    EntryCellType,
    typeof renderEntry
  >),
  history: ({ item }: { readonly item: { readonly data: Rows["history"] } }) => (
    <LoadEarlier {...item.data} />
  ),
  worktreeSetup: ({ item }: { readonly item: { readonly data: Rows["worktreeSetup"] } }) =>
    item.data.setup === null ? (
      <WorktreePreparingHeader />
    ) : (
      <WorktreeSetupCard {...item.data.setup} chipCarried={item.data.chipCarried} />
    ),
  pendingGuest: ({ item }: { readonly item: { readonly data: Rows["pendingGuest"] } }) => (
    <PendingGuestMessageRow guestName={item.data.guestName} message={item.data.message} />
  ),
  botReply: ({ item }: { readonly item: { readonly data: BotMessageRow } }) => (
    <BotReplyRow row={item.data} />
  ),
  botUser: ({ item }: { readonly item: { readonly data: BotUserMessageRow } }) => (
    <BotUserRow row={item.data} />
  ),
  botExtra: ({ item }: { readonly item: { readonly data: Rows["botExtra"] } }) => (
    <BotChatExtra {...item.data} />
  ),
  mergeBack: () => <PendingMergeBackRow />,
  lifecycle: ({ item }: { readonly item: { readonly data: Rows["lifecycle"] } }) => (
    <ThreadLifecycleRow {...item.data} />
  ),
} satisfies ListRenderers<Rows>;

/** The header buttons a bot's chat keeps: it is not a coding session, so no files or Git. */
const BOT_BAR_ACTIONS: ReadonlySet<string> = new Set(["host-pressure", "devices", "browser"]);

const MAX_RETAINED_FEED_CACHES = 8;
const threadFeedCaches = new Map<string, ThreadFeedCache>();

/** Reuses a thread's feed cache across reopens, so a recently viewed thread rebuilds incrementally. */
function acquireThreadFeedCache(threadRef: ScopedThreadRef): ThreadFeedCache {
  const key = `${threadRef.environmentId}:${threadRef.threadId}`;
  const existing = threadFeedCaches.get(key);
  if (existing !== undefined) {
    threadFeedCaches.delete(key);
    threadFeedCaches.set(key, existing);
    return existing;
  }
  if (threadFeedCaches.size >= MAX_RETAINED_FEED_CACHES) {
    threadFeedCaches.delete(threadFeedCaches.keys().next().value!);
  }
  const created = createThreadFeedCache();
  threadFeedCaches.set(key, created);
  return created;
}

const sameIds = (left: ReadonlyArray<string>, right: ReadonlyArray<string>) =>
  left === right ||
  (left.length === right.length && left.every((id, index) => id === right[index]));

const NO_EXPANDED_ROWS: ReadonlyArray<string> = [];
const NO_FEED_ENTRIES: ReadonlyArray<ThreadFeedEntry> = [];
const NO_APPROVALS: ReadonlyArray<never> = [];
const NO_MESSAGE_IDS: ReadonlySet<MessageId> = new Set();

type BotUserMessageRow = BotMessageRow & {
  readonly entry: Extract<ThreadFeedEntry, { type: "message" }>;
};

const isUserBubble = (row: BotChatRow | undefined) =>
  row?.type === "message" &&
  row.message.role === "user" &&
  !isAutomationMessage(row.message) &&
  !isThreadMoveMessage(row.message);

interface OutgoingRow {
  readonly message: OutgoingMessage;
  readonly entry: ReturnType<typeof outgoingFeedEntry>;
}

/** The run a row of a bot's chat is the outcome of. */
function botRowRunId(item: ListItem<Rows>): RunId | null {
  if (item.type === "botReply") {
    const { entry } = item.data;
    return entry.type === "message" ? entry.message.runId : entry.runId;
  }
  if (item.type !== "botExtra") return null;
  const { row } = item.data;
  if (row.type === "bot-failed" || row.type === "bot-status") return row.runId;
  return row.type === "bot-extra" && row.extra.kind === "run-failed" ? row.extra.runId : null;
}

/** A bot chat's rows as list cells; a render or an app keeps the timeline's own. */
function botChatItems(
  chatRows: ReadonlyArray<BotChatRow>,
  input: {
    readonly toRow: (entry: ThreadFeedEntry) => ListItem<Rows>;
    readonly expandedRows: ReadonlySet<string>;
    readonly jump: { readonly key: string; readonly flash: number } | null;
    readonly outgoing: ReadonlyArray<OutgoingRow>;
  },
): Array<ListItem<Rows>> {
  return chatRows.map((row, index): ListItem<Rows> => {
    const previous = chatRows[index - 1];
    const next = chatRows[index + 1];
    const shared = {
      expanded: input.expandedRows.has(row.id),
      flash: input.jump?.key === row.id ? input.jump.flash : 0,
    };
    switch (row.type) {
      case "message":
        if (row.message.role !== "user") {
          return {
            type: "botReply",
            key: row.id,
            data: {
              entry: row,
              groupedWithPrevious: isBotReply(previous),
              groupedWithNext: isBotReply(next),
              ...shared,
            },
          };
        }
        return isUserBubble(row)
          ? {
              type: "botUser",
              key: row.id,
              data: {
                entry: row,
                groupedWithPrevious: isUserBubble(previous),
                groupedWithNext: isUserBubble(next),
                ...shared,
                outgoing: input.outgoing.find(({ entry }) => entry === row)?.message,
              },
            }
          : input.toRow(row);
      case "sent-message":
        return {
          type: "botReply",
          key: row.id,
          data: {
            entry: row,
            groupedWithPrevious: isBotReply(previous),
            groupedWithNext: isBotReply(next),
            ...shared,
          },
        };
      case "bot-time":
      case "bot-seen":
      case "bot-status":
      case "bot-failed":
      case "bot-extra":
      case "bot-choices":
      case "bot-sessions":
      case "bot-ok":
      case "bot-note":
        return { type: "botExtra", key: row.id, data: { row, flash: shared.flash } };
      default:
        return input.toRow(row);
    }
  });
}

/** A new thread's first message as its feed row, until the server lists the real one. */
function pendingMessageEntry(pending: PendingThreadMessage): TimelineRow["entry"] {
  const recordings = pending.attachments.filter((file) => voiceMessageDuration(file) !== null);
  const media: string[] = [];
  const files: string[] = [];
  for (const file of pending.attachments) {
    if (voiceMessageDuration(file) !== null) continue;
    if (recordings.length > 0 && (imageMimeType(file) !== null || videoMimeType(file) !== null)) {
      media.push(file.name);
    } else {
      files.push(file.name);
    }
  }
  return {
    type: "message",
    id: pending.messageId,
    createdAt: pending.createdAt,
    pendingRecordings: recordings.filter((file) => "path" in file),
    pendingMediaLabel: media.join(", "),
    pendingFileLabel: recordings.length > 0 ? files.join(", ") : "",
    message: {
      id: pending.messageId,
      role: "user",
      text: recordings.length > 0 || pending.text.trim() ? pending.text : files.join(", "),
      attachments: recordings.filter((file) => "type" in file),
      runId: null,
      streaming: false,
      visibility: "local",
      sourceThreadId: pending.threadId,
      createdAt: pending.createdAt,
      updatedAt: pending.createdAt,
    },
  };
}

function expandedIdsForEntry(
  entry: ThreadFeedEntry,
  expandedRows: ReadonlySet<string>,
): ReadonlyArray<string> {
  if (expandedRows.size === 0) return NO_EXPANDED_ROWS;
  if (entry.type === "message") {
    const rowId = automationRowId(entry.message.id);
    return expandedRows.has(rowId) ? [rowId] : NO_EXPANDED_ROWS;
  }
  if (entry.type !== "activity-group") return NO_EXPANDED_ROWS;
  let matchingIds: Array<string> | undefined;
  if (expandedRows.has(entry.id)) matchingIds = [entry.id];
  for (const activity of entry.activities) {
    if (expandedRows.has(activity.id)) (matchingIds ??= []).push(activity.id);
  }
  return matchingIds ?? NO_EXPANDED_ROWS;
}

/** An open tool group as one list row per call, because a list cell mounts all it holds at once. */
function listedEntries(entry: ThreadFeedEntry): ReadonlyArray<ThreadFeedEntry> {
  if (
    entry.type !== "activity-group" ||
    entry.activities.length < 2 ||
    !entry.activities[0]?.groupedToolDetail
  ) {
    return [entry];
  }
  return entry.activities.map((activity, index) => ({
    ...entry,
    id: `${entry.id}:${activity.id}`,
    activities: [activity],
    ...(index < entry.activities.length - 1 ? { continuesWorkLog: true } : {}),
  }));
}

function toggled<T>(set: ReadonlySet<T>, value: T): ReadonlySet<T> {
  const next = new Set(set);
  if (next.has(value)) next.delete(value);
  else next.add(value);
  return next;
}

type ThreadInspectorMode =
  | "files"
  | "git"
  | "review"
  | "terminal"
  | "agents"
  | "browser"
  | "device"
  | "preview";

export type ThreadInspectorPreviewProps = DetailRoutes["Thread"] & {
  readonly onMaximize: () => void;
  readonly onBackToAgents?: () => void;
};

/**
 * apps/mobile's thread sync status: cached messages are checking in while the environment is
 * connected, shown once that has lasted `SYNCING_SHOW_DELAY_MS`. A thread that reads live can
 * still be behind while its socket has not answered since the app came back.
 */
function useSyncingMessages(threadRef: ScopedThreadRef, hasDetail: boolean) {
  const { environmentId, threadId } = threadRef;
  // A stream error keeps `cached` but shows as an error, so it never reads as syncing.
  const status = useAtomValue(threadStateAtom(environmentId, threadId), (result) => {
    const state = AsyncResult.getOrElse(result, () => EMPTY_ENVIRONMENT_THREAD_STATE);
    return Option.isSome(state.error) ? null : state.status;
  });
  const unconfirmed = useAtomValue(unconfirmedEnvironmentAtom(environmentId));
  const connected =
    useAtomValue(environmentPresentations.connectionPhaseAtom(environmentId)) === "connected";
  const checkingIn =
    hasDetail &&
    connected &&
    (status === "cached" || status === "synchronizing" || (unconfirmed && status === "live"));
  const [shown, setShown] = useState(false);
  if (!checkingIn && shown) setShown(false);
  useEffect(() => {
    if (!checkingIn) return;
    const timer = setTimeout(() => setShown(true), SYNCING_SHOW_DELAY_MS);
    return () => clearTimeout(timer);
  }, [checkingIn]);
  return checkingIn && shown;
}

export function ThreadScreen(props?: { readonly inspectorPreview?: ThreadInspectorPreviewProps }) {
  const theme = useTheme();
  const bottomInset = useBottomInset();
  const contentSides = useThreadContentInsets();
  const posture = useIOSChromePosture();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const routeParams = useRoute().params as DetailRoutes["Thread"];
  const inspectorPreview = props?.inspectorPreview;
  const params = inspectorPreview ?? routeParams;
  const { environmentId, threadId } = params;
  const canUseInspectorColumn = useCanUseSplitInspector() && inspectorPreview === undefined;
  const canUseInspector = useCanUseInspectorSheet() && inspectorPreview === undefined;
  const split = useOptionalSplitView();
  const [chosenInspectorMode, setChosenInspectorMode] = useState<ThreadInspectorMode | null>(null);
  const [inspectorTerminalId, setInspectorTerminalId] = useState<string | undefined>(undefined);
  const [previewTarget, setPreviewTarget] = useState<ThreadInspectorPreviewTarget | null>(null);
  const [awayFromEnd, setAwayFromEnd] = useState(false);
  const insetRef = useRef<KeyboardInsetView | null>(null);
  const environmentLabel = useAtomValue(
    settingsTargetsAtom,
    (targets) => targets.find((entry) => entry.environmentId === environmentId)?.label,
  );
  const [threadRef] = useState<ScopedThreadRef>(() => ({ environmentId, threadId }));
  useAtomMount(threadStreamHaptics(threadRef));
  const clearedBot = useFollowClearedBotChat(threadRef);
  const bot = useBotForThread(threadRef) ?? clearedBot;
  const showsBotWork = useBotShowWork(bot);
  // A bot's thread reads as a chat unless the user asked to see its work.
  const showsBotChat = bot !== null && !showsBotWork;
  const [replyTo, setReplyTo] = useState<ResponseContextRecord | null>(null);
  const clearReply = useCallback(() => setReplyTo(null), []);
  const showEnd = useCallback(() => insetRef.current?.scrollToEnd(), []);
  const restsAtEnd = useCallback(() => insetRef.current?.restsAtEnd() ?? true, []);
  // Android's list goes back to the end it rests at before it aligns the row it jumps to.
  const leaveEnd = useCallback(() => {
    const inset = insetRef.current;
    if (Platform.OS !== "android" || inset === null) return;
    inset.anchorsToEnd = false;
    setTimeout(() => {
      inset.anchorsToEnd = true;
    }, 700);
  }, []);
  const replyToMessage = useCallback(
    (record: ResponseContextRecord) => {
      setReplyTo(record);
      focusComposer(threadRef);
    },
    [threadRef],
  );
  const botName = bot?.bot.name ?? null;
  const composerBotChat = useMemo(
    () =>
      !showsBotChat || botName === null
        ? undefined
        : { name: botName, reply: replyTo, onClearReply: clearReply },
    [botName, clearReply, replyTo, showsBotChat],
  );
  const showNewReplies = useCallback(
    (count: number) =>
      insetRef.current?.setEndBadge(
        count === 0 ? "" : count > 99 ? "99+" : String(count),
        theme.primary,
        theme.primaryForeground,
      ),
    [theme],
  );
  const bindInset = useCallback(
    (view: KeyboardInsetView | null) => {
      insetRef.current = view;
      if (view === null || !showsBotChat) return;
      view.setOnEndButtonShown(setAwayFromEnd);
      return () => {
        view.setOnEndButtonShown(undefined);
        insetRef.current = null;
      };
    },
    [showsBotChat],
  );

  const thread = useAtomValue(environmentThreadDetails.threadOutlineAtom(threadRef));
  const syncingMessages = useSyncingMessages(threadRef, thread !== null);
  const offline = useAtomValue(offlineEnvironmentIdsAtom, (ids) => ids.has(environmentId));
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(threadRef));
  const titleMenu = useThreadTitleMenu(environmentId, inspectorPreview ? null : shell);
  const providers = useAtomValue(serverEnvironment.providersValueAtom(environmentId));
  const requests = useAtomValue(environmentThreadDetails.pendingRequestsAtom(threadRef));
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  const approval = requests?.approvals[0] ?? null;
  const userInput = requests?.userInputs[0] ?? null;
  const runControls = useThreadRunControls(threadRef);
  const runStop = useThreadRunStop(threadRef);
  const guestShare = useThreadGuestShare(threadRef);

  // This screen shows one thread of one environment for its lifetime, so the run names the target.
  const confirmedStopRunIds = useRef(new Set<RunId>());
  const stop = async () => {
    const runId = runControls.interruptibleRunId;
    if (runId === null) return;
    // A bot picks up where it was with one message, so stopping it costs nothing to ask about.
    if (bot === null && !confirmedStopRunIds.current.has(runId)) {
      const confirmed = await confirm({
        title: m(msg("Stop agent?")),
        message: m(msg`Stop ${{ label: shell?.title ?? params.title }}?`),
        confirmText: m(msg({ context: "verb, confirm button" })`Stop`),
        destructive: true,
      });
      if (!confirmed) return;
      // The run can end, or another start, while the alert is up.
      const current = appAtomRegistry.get(environmentThreadDetails.threadAtom(threadRef));
      const runtime = current === null ? null : deriveThreadRuntime(current.projection);
      if (!threadRuntimeHasInterruptibleRun(runtime) || runtime?.activeRunId !== runId) return;
      confirmedStopRunIds.current.add(runId);
    }
    await stopThread(threadRef, runId);
  };
  const missingWorkspace = useMissingWorkspace(shell);
  const resume = async () => {
    if (missingWorkspace !== null) return;
    const result = await resumeThreadRun(
      threadRef,
      appAtomRegistry.get(composerSettingsAtom(threadRef)).modelSelection ?? null,
    );
    if (result?._tag === "Failure" && isBackgroundWorkRefusal(squashAtomCommandFailure(result))) {
      showBackgroundWork();
    }
  };

  const projectId = shell?.projectId ?? thread?.projection.thread.projectId ?? null;
  const project = useAtomValue(projectAtomOrNone(environmentId, projectId));
  const projectGroupingMode = useAtomValue(preferencesAtom, (p) => p.projectGroupingMode);
  const m = useMessages();
  // A stable selector runs once per change to the project list, not once per render.
  const selectProjectTitle = useCallback(
    (projects: ReadonlyArray<EnvironmentProject>) =>
      project === null
        ? null
        : (scratchProjectDefaultLabel(project, m) ??
          resolveProjectDisplayTitle(project, projects, {
            sidebarProjectGroupingMode: projectGroupingMode,
            sidebarProjectGroupingOverrides: {},
          })),
    [m, project, projectGroupingMode],
  );
  // The route's subtitle stands in until the project reaches this client.
  const projectTitle =
    useAtomValue(environmentProjects.projectsAtom, selectProjectTitle) ?? params.subtitle;

  useEffect(() => {
    void visitThread(threadRef);
  }, [threadRef]);

  const focused = useIsFocused();
  const shellRun = shell?.latestRun ?? null;
  useEffect(() => {
    if (focused && inspectorPreview === undefined) reviewPrompt.threadShown(shellRun);
  }, [focused, inspectorPreview, shellRun]);

  useEffect(() => {
    if (projectId === null) return;
    const project = appAtomRegistry.get(
      environmentProjects.projectAtom({ environmentId, projectId }),
    );
    const config = appAtomRegistry.get(serverEnvironment.configValueAtom(environmentId));
    if (
      project === null ||
      config === null ||
      isScratchProject(project, config.scratchWorkspaceRoot)
    ) {
      return;
    }
    const last = readPreferences().lastThreadProject;
    if (last?.environmentId === environmentId && last.projectId === projectId) return;
    void savePreferences({ lastThreadProject: { environmentId, projectId } });
  }, [environmentId, projectId]);

  const projection = thread?.projection ?? null;
  const promptSuggestion = usePromptSuggestion(environmentId, shell, projection?.runs ?? []);
  const isProviderSubagent = shell !== null && isProviderNativeSubagentThread(shell.source);
  const handoffClosesComposer = shell !== null && threadHandoffClosesComposer(shell.handoff);
  const canMoveThreads = useCanMoveThreads(environmentId);
  const canMoveWorkspace =
    useCanMoveThreadWorkspace(environmentId) &&
    shell !== null &&
    shell.archivedAt === null &&
    threadCanChangeProject(shell);
  const hostPressure = useThreadHostPressureNote(environmentId, threadId);

  const { cwd } = useThreadWorkspace(threadRef);
  const activeInspectorMode: ThreadInspectorMode = (() => {
    if (chosenInspectorMode !== null) {
      if (chosenInspectorMode === "files" && cwd === null) return "git";
      if (chosenInspectorMode === "preview" && previewTarget === null) {
        return cwd === null ? "git" : "files";
      }
      return chosenInspectorMode;
    }
    return cwd === null ? "git" : "files";
  })();

  const openInspectorMode = useCallback(
    (mode: ThreadInspectorMode) => {
      if (!canUseInspector || split === null) return;
      setChosenInspectorMode(mode);
      split.showInspector();
    },
    [canUseInspector, split],
  );
  const toggleInspectorMode = useCallback(
    (mode: ThreadInspectorMode) => {
      if (!canUseInspector || split === null) return;
      if (split.isInspectorVisible && activeInspectorMode === mode) {
        split.hideInspector();
      } else {
        setChosenInspectorMode(mode);
        split.showInspector();
      }
    },
    [activeInspectorMode, canUseInspector, split],
  );
  const openInspectorPreview = useCallback(
    (target: ThreadInspectorPreviewTarget) => {
      if (!canUseInspectorColumn || split === null) return;
      if (
        target.type === "thread" &&
        target.environmentId === environmentId &&
        target.threadId === threadId
      ) {
        split.hideInspector();
        return;
      }
      setPreviewTarget(target);
      setChosenInspectorMode("preview");
      split.showInspector();
    },
    [canUseInspectorColumn, environmentId, split, threadId],
  );

  const threadInspectorShortcuts = useMemo(
    () =>
      canUseInspectorColumn ? (["agents", "files", "terminal", "review"] as const) : ([] as const),
    [canUseInspectorColumn],
  );
  useHardwareKeyboardCommand(threadInspectorShortcuts, (command) => {
    if (!canUseInspectorColumn) return false;
    if (command === "agents") {
      toggleInspectorMode("agents");
      return true;
    }
    if (command === "files") {
      if (cwd === null) return false;
      toggleInspectorMode("files");
      return true;
    }
    if (command === "terminal") {
      toggleInspectorMode("terminal");
      return true;
    }
    if (command === "review") {
      toggleInspectorMode("review");
      return true;
    }
    return false;
  });

  const gitMenu = useThreadGitMenu({
    threadRef,
    projection,
    navigation,
    ...(canUseInspector
      ? {
          ...(canUseInspectorColumn ? { onOpenReview: () => openInspectorMode("review") } : {}),
          onOpenGitOverview: () => openInspectorMode("git"),
        }
      : {}),
  });
  const terminalMenuItems = useThreadTerminalMenu({
    threadRef,
    navigation,
    ...(canUseInspectorColumn
      ? {
          onOpenTerminal: (terminalId?: string) => {
            setInspectorTerminalId(terminalId);
            openInspectorMode("terminal");
          },
        }
      : {}),
  });
  const canShareWithGuest = useCanShareWithGuest(environmentId);
  const { totalCount: linkedPullRequests, hasOverflow: hasLinkedPullRequestOverflow } =
    gitMenu.linkedPullRequests;
  const hasSubagents = useThreadHasSubagents(threadRef);
  const openAgents = useCallback(() => {
    if (canUseInspectorColumn) toggleInspectorMode("agents");
    else navigation.push("ThreadAgents", threadRef);
  }, [canUseInspectorColumn, navigation, threadRef, toggleInspectorMode]);
  const hasDevin = useAtomValue(
    serverEnvironment.configValueAtom(environmentId),
    (config) => config?.availableEditors.includes("devin") === true,
  );
  const worktreePath = useAtomValue(environmentThreadDetails.worktreePathAtom(threadRef));
  // A thread bound for a worktree opens there or not at all, never in the project's own checkout.
  const requiresWorktreePath = useMemo(
    () =>
      projection === null ||
      projection.runs.findLast((run) => run.workspacePreparation !== undefined)
        ?.workspacePreparation?.type === "worktree",
    [projection],
  );
  const editorCwd = requiresWorktreePath ? (worktreePath ?? shell?.worktreePath ?? null) : cwd;
  const openInDevin = async () => {
    if (editorCwd === null || !readEnvironmentScope(environmentId, AuthOrchestrationOperateScope)) {
      return;
    }
    const result = await runAtomCommand(
      appAtomRegistry,
      shellEnvironment.openInEditor,
      { environmentId, input: { cwd: editorCwd, editor: "devin" } },
      { reportFailure: false },
    );
    if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return;
    const error = squashAtomCommandFailure(result);
    void showAlert(
      m(msg`Open in ${{ editor: "Devin" }}`),
      errorDisplayMessage(error, m) ?? String(error),
    );
  };

  const canContinueElsewhere =
    canMoveThreads &&
    shell !== null &&
    !isProviderSubagent &&
    shell.handoff?.state !== "departed" &&
    shell.handoff?.state !== "departing";

  const sideChats = useAtomValue(environmentThreadShells.sideChatsAtom(threadRef));
  const pendingSideChats = sideChats.filter(resolveThreadRequest);
  const backgroundTasks = shell?.pendingBackgroundTasks ?? [];
  const hasComposer = !isProviderSubagent && !handoffClosesComposer;
  // Work waiting on the user always shows its own line; the toggle is for the rest.
  const canShowBackground =
    hasComposer && backgroundTasks.some((task) => task.needsUserAction !== true);
  const canShowSideChats = hasComposer && sideChats.length > pendingSideChats.length;
  const [accessory, setAccessory] = useState<"side-chats" | "background" | null>(null);
  if (
    (accessory === "side-chats" && !canShowSideChats) ||
    (accessory === "background" && !canShowBackground)
  ) {
    setAccessory(null);
  }
  // A refused message says to press Stop, which only the background line has.
  const refusedRunId = canShowBackground ? backgroundWorkRefusedRunId(shell) : null;
  const [seenRefusedRunId, setSeenRefusedRunId] = useState<string | null>(null);
  if (refusedRunId !== seenRefusedRunId) {
    setSeenRefusedRunId(refusedRunId);
    if (refusedRunId !== null) setAccessory("background");
  }
  const showBackgroundWork = useCallback(() => setAccessory("background"), []);
  const hideAccessory = useCallback(() => setAccessory(null), []);
  const activityMenuItems = [
    ...(canShowSideChats
      ? [
          {
            id: "thread-side-chats",
            title: m(msg("Side chats")),
            icon: "bubble.left.and.bubble.right",
            selected: accessory === "side-chats",
            onPress: () => setAccessory(accessory === "side-chats" ? null : "side-chats"),
          },
        ]
      : []),
    ...(canShowBackground
      ? [
          {
            id: "thread-background-work",
            title: m(msg("Background work")),
            icon: "terminal",
            selected: accessory === "background",
            onPress: () => setAccessory(accessory === "background" ? null : "background"),
          },
        ]
      : []),
  ];

  // apps/mobile reaches these from its command palette and the thread row; Nitro has no palette.
  const threadMenuItems = [
    ...activityMenuItems,
    ...(hasDevin && editorCwd !== null
      ? [
          {
            id: "thread-open-in-devin",
            title: m(msg`Open in ${{ editor: "Devin" }}`),
            icon: "desktopcomputer",
            ...(environmentLabel === undefined ? {} : { subtitle: environmentLabel }),
            disabled: !canOperate,
            onPress: () => void openInDevin(),
          },
        ]
      : []),
    ...(hasSubagents
      ? [
          {
            id: "thread-agents",
            title: m(msg("Agents")),
            icon: "person.2",
            onPress: openAgents,
          },
        ]
      : []),
    ...(linkedPullRequests > 0 && !hasLinkedPullRequestOverflow
      ? [
          {
            id: "thread-pull-requests",
            title: m(msg("Linked pull requests")),
            icon: "arrow.triangle.pull",
            subtitle: m(
              msg`${plural({ count: linkedPullRequests }, { other: part`${{ count: linkedPullRequests }} linked` })}`,
            ),
            onPress: () => navigation.push("ThreadPullRequests", threadRef),
          },
        ]
      : []),
    ...(canShareWithGuest
      ? [
          {
            id: "thread-share-guest",
            title: m(msg("Share with guest")),
            icon: "person.badge.plus",
            onPress: () => navigation.push("ThreadGuestShare", threadRef),
          },
        ]
      : []),
    ...(canMoveWorkspace
      ? [
          {
            id: "thread-move-workspace",
            title: m(msg("Move to project…")),
            icon: "folder",
            disabled: !threadRuntimeCanArchive(shell.runtime),
            onPress: () => navigation.push("ThreadWorkspace", { ...threadRef, mode: "project" }),
          },
        ]
      : []),
    ...(canContinueElsewhere
      ? [
          {
            id: "thread-handoff",
            title: m(msg("Continue on another machine")),
            icon: "arrow.up.right",
            disabled: !threadRuntimeCanArchive(shell.runtime),
            onPress: () => navigation.push("ThreadHandoff", threadRef),
          },
        ]
      : []),
  ];
  const serverBrowserEnabled = useServerBrowserEnabled(environmentId);
  const browserTabCount = useThreadServerBrowserTabCount({
    environmentId,
    threadId,
    enabled: serverBrowserEnabled,
  });
  const deviceSupportEnabled = useDeviceSupportEnabled(environmentId);
  const devicePreviewCount = useThreadDevicePreviewCount({
    environmentId,
    threadId,
    enabled: deviceSupportEnabled,
  });
  const openBrowserPreviewScreen = useOpenBrowserPreview(environmentId, threadId);
  const openBrowserPreview = () => {
    if (canUseInspectorColumn) toggleInspectorMode("browser");
    else openBrowserPreviewScreen();
  };
  const openDevicePreview = () => {
    if (canUseInspectorColumn) toggleInspectorMode("device");
    else navigation.push("ThreadDevicePreview", { environmentId, threadId });
  };
  const previewRevision =
    previewTarget === null
      ? ""
      : previewTarget.type === "localPreview"
        ? `local:${previewTarget.environmentId}:${previewTarget.url}`
        : previewTarget.type === "linkedThread"
          ? `linked:${previewTarget.viaEnvironmentId}:${previewTarget.environmentId}:${previewTarget.threadId}:${previewTarget.fromAgents ? "agents" : ""}`
          : `thread:${previewTarget.environmentId}:${previewTarget.threadId}:${previewTarget.fromAgents ? "agents" : ""}`;
  const shouldMountInspector =
    canUseInspector &&
    (canUseInspectorColumn || chosenInspectorMode !== null || split?.isInspectorVisible === true);
  const inspectorConfig: SplitInspectorConfig | null = !shouldMountInspector
    ? null
    : {
        active: activeInspectorMode,
        revision: `${cwd ?? ""}|${inspectorTerminalId ?? ""}|${previewRevision}`,
        panes: [
          ...(cwd === null
            ? []
            : [
                {
                  key: "files",
                  title: m(msg({ context: "screen title, workspace files" })`Files`),
                  render: () => (
                    <ThreadFilesInspectorPane
                      environmentId={environmentId}
                      threadId={threadId}
                      onSelectFile={(path) =>
                        navigation.push("ThreadFile", { environmentId, threadId, path })
                      }
                    />
                  ),
                },
              ]),
          {
            key: "git",
            title: m(msg({ context: "screen title" })`Git`),
            render: () => (
              <GitOverviewScreen
                inspector={{
                  environmentId,
                  threadId,
                  onReviewChanges: () => {
                    if (canUseInspectorColumn) {
                      openInspectorMode("review");
                    } else {
                      navigation.push("ThreadReview", { environmentId, threadId });
                    }
                  },
                }}
              />
            ),
          },
          {
            key: "review",
            title: m(msg({ context: "screen title, thread code review" })`Review`),
            render: () => (
              <ThreadReviewScreen
                inspector={{
                  environmentId,
                  threadId,
                  onMaximize: () => {
                    navigation.push("ThreadReview", { environmentId, threadId });
                  },
                }}
              />
            ),
          },
          {
            key: "terminal",
            title: m(msg({ context: "screen title" })`Terminal`),
            render: () => (
              <ThreadTerminalScreen
                inspector={{
                  environmentId,
                  threadId,
                  terminalId: inspectorTerminalId,
                  onSelectTerminalId: setInspectorTerminalId,
                  onMaximize: (activeTerminalId) => {
                    navigation.push("ThreadTerminal", {
                      environmentId,
                      threadId,
                      terminalId: activeTerminalId,
                    });
                  },
                  onClose: () => split?.hideInspector(),
                }}
              />
            ),
          },
          {
            key: "agents",
            title: m(msg("Agents")),
            render: () => (
              <ThreadInspectorPreviewContext.Provider
                value={canUseInspectorColumn ? openInspectorPreview : null}
              >
                <ThreadAgentsScreen
                  key={`${environmentId}:${threadId}`}
                  inspector={{ environmentId, threadId }}
                />
              </ThreadInspectorPreviewContext.Provider>
            ),
          },
          {
            key: "browser",
            title: m(msg({ context: "screen title" })`Browser`),
            headerShown: false,
            render: () => (
              <BrowserPreviewScreen
                inspector={{
                  environmentId,
                  threadId,
                  onClose: () => split?.hideInspector(),
                  onMaximize: (tabId) => {
                    navigation.push("ThreadBrowserPreview", {
                      environmentId,
                      threadId,
                      ...(tabId === null ? {} : { tabId }),
                    });
                  },
                }}
              />
            ),
          },
          {
            key: "device",
            title: m(msg({ context: "screen title" })`Devices`),
            headerShown: false,
            render: () => (
              <DevicePreviewScreen
                inspector={{
                  environmentId,
                  threadId,
                  onClose: () => split?.hideInspector(),
                  onMaximize: (deviceKey) => {
                    navigation.push("ThreadDevicePreview", {
                      environmentId,
                      threadId,
                      ...(deviceKey === null ? {} : { deviceKey }),
                    });
                  },
                }}
              />
            ),
          },
          ...(previewTarget === null
            ? []
            : [
                {
                  key: "preview",
                  title:
                    previewTarget.type === "localPreview"
                      ? m(msg({ context: "screen title" })`Browser`)
                      : (previewTarget.title ?? m(msg("Thread"))),
                  headerShown: previewTarget.type !== "localPreview",
                  render: () => {
                    if (previewTarget.type === "localPreview") {
                      return (
                        <LocalPreviewScreen
                          key={`${previewTarget.environmentId}:${previewTarget.url}`}
                          inspector={{
                            environmentId: previewTarget.environmentId,
                            url: previewTarget.url,
                            onClose: () => split?.hideInspector(),
                            onMaximize: (url) => {
                              navigation.push("ThreadLocalPreview", {
                                environmentId: previewTarget.environmentId,
                                url,
                              });
                            },
                          }}
                        />
                      );
                    }
                    if (previewTarget.type === "linkedThread") {
                      return (
                        <LinkedThreadScreen
                          key={`${previewTarget.viaEnvironmentId}:${previewTarget.environmentId}:${previewTarget.threadId}`}
                          inspector={{
                            viaEnvironmentId: previewTarget.viaEnvironmentId,
                            environmentId: previewTarget.environmentId,
                            threadId: previewTarget.threadId,
                            label: previewTarget.label,
                            ...(previewTarget.title === undefined
                              ? {}
                              : { title: previewTarget.title }),
                            ...(previewTarget.fromAgents
                              ? { onBackToAgents: () => openInspectorMode("agents") }
                              : {}),
                            onMaximize: () => {
                              navigation.push("LinkedThread", {
                                viaEnvironmentId: previewTarget.viaEnvironmentId,
                                environmentId: previewTarget.environmentId,
                                threadId: previewTarget.threadId,
                                label: previewTarget.label,
                                ...(previewTarget.title === undefined
                                  ? {}
                                  : { title: previewTarget.title }),
                              });
                            },
                          }}
                        />
                      );
                    }
                    return (
                      <ThreadScreen
                        key={`${previewTarget.environmentId}:${previewTarget.threadId}`}
                        inspectorPreview={{
                          environmentId: previewTarget.environmentId,
                          threadId: previewTarget.threadId,
                          title: previewTarget.title,
                          subtitle: "",
                          ...(previewTarget.fromAgents
                            ? { onBackToAgents: () => openInspectorMode("agents") }
                            : {}),
                          onMaximize: () => {
                            navigation.push("Thread", {
                              environmentId: previewTarget.environmentId,
                              threadId: previewTarget.threadId,
                              title: previewTarget.title,
                              subtitle: "",
                            });
                          },
                        }}
                      />
                    );
                  },
                },
              ]),
        ],
      };

  // apps/mobile shows these beside its floating working control; here they are header buttons.
  const headerActions = [
    ...(inspectorPreview?.onBackToAgents === undefined
      ? []
      : [
          {
            id: "back-to-agents",
            title: m(msg("Agents")),
            systemImage: "chevron.left",
          },
        ]),
    ...(inspectorPreview === undefined
      ? []
      : [
          {
            id: "maximize",
            title: m(msg("Expand")),
            systemImage: "arrow.up.left.and.arrow.down.right",
          },
        ]),
    ...(hostPressure === null
      ? []
      : [
          {
            id: "host-pressure",
            title: hostPressure.title,
            systemImage: "exclamationmark.triangle",
          },
        ]),
    ...(devicePreviewCount > 0 && inspectorPreview === undefined
      ? [
          {
            id: "devices",
            title: m(
              msg`${plural({ count: devicePreviewCount }, { "=1": "View device", other: part`View ${{ count: devicePreviewCount }} devices` })}`,
            ),
            systemImage: "iphone",
          },
        ]
      : []),
    ...(browserTabCount > 0 && inspectorPreview === undefined
      ? [
          {
            id: "browser",
            title: m(
              msg`${plural({ count: browserTabCount }, { "=1": "View browser", other: part`View ${{ count: browserTabCount }} browser tabs` })}`,
            ),
            systemImage: "globe",
          },
        ]
      : []),
    ...(cwd === null || inspectorPreview !== undefined
      ? []
      : [
          { id: "files", title: m(msg("Files")), systemImage: "folder" },
          ...(Platform.OS === "android"
            ? [
                {
                  id: "git",
                  title: m(msg({ context: "screen title" })`Git`),
                  systemImage: "arrow.triangle.branch",
                },
              ]
            : []),
          // A phone's title needs the width, so there the terminals stay in the thread's menu.
          ...(Platform.OS === "android" && canUseInspectorColumn
            ? [
                {
                  id: "terminal",
                  title: m(msg({ context: "screen title" })`Terminal`),
                  systemImage: "terminal",
                },
              ]
            : []),
        ]),
    ...(canUseInspectorColumn && cwd === null
      ? [{ id: "inspector", title: m(msg("Toggle inspector")), systemImage: "sidebar.right" }]
      : []),
  ];

  // Held while equal, so a tool call's start and finish renders the timeline pane alone.
  const selectActivity = useMemo(
    () => (projection: ThreadStructure | null) => {
      if (projection === null) {
        return {
          latestRun: null,
          runlessWorkStartedAt: null,
          activeWorkStartedAt: null,
          providerSubagentStatus: null,
        };
      }
      const latestRun = deriveThreadActivityRun(projection, providers ?? undefined);
      const runtime = deriveThreadStructureRuntime(projection);
      const runlessWorkStartedAt = deriveRunlessWorkStartedAt(projection);
      return {
        latestRun,
        runlessWorkStartedAt,
        activeWorkStartedAt:
          resolveThreadWorkingStartedAt({ latestRun, runtime }) ?? runlessWorkStartedAt,
        providerSubagentStatus: deriveProviderSubagentStatus(projection),
      };
    },
    [providers],
  );
  const { latestRun, runlessWorkStartedAt, activeWorkStartedAt, providerSubagentStatus } =
    useAtomValue(environmentThreadDetails.structureValueAtom(threadRef, selectActivity));

  const providerSubagentProvider =
    isProviderSubagent && shell
      ? (providers?.find((candidate) => candidate.instanceId === shell.modelSelection.instanceId) ??
        null)
      : null;
  const providerSubagentModel =
    providerSubagentProvider && shell
      ? (providerSubagentProvider.models.find(
          (candidate) => candidate.slug === shell.modelSelection.model,
        ) ?? null)
      : null;

  const title = shell?.title ?? params.title;
  const connectionStatus = offline
    ? m(msg({ context: "connection status" })`Offline`)
    : syncingMessages
      ? m(msg("Syncing messages…"))
      : null;
  const place =
    environmentLabel !== undefined ? `${projectTitle} · ${environmentLabel}` : projectTitle;
  // A running git action shows here, like apps/mobile's progress toast.
  const subtitle =
    gitMenu.busy ?? (offline ? `${connectionStatus} · ${place}` : (connectionStatus ?? place));
  const header =
    titleMenu && Platform.OS === "ios" && !posture.startsWith("duo")
      ? iosThreadMenuTitle(
          title,
          subtitle,
          contentSides.contentWidth,
          headerActions.length + 1 + Number(canUseInspectorColumn && terminalMenuItems.length > 0),
        )
      : { title, subtitle };

  const watchMenu = useBotWatchMenu(threadRef);
  const onHeaderAction = (id: string) => {
    if (id === "back-to-agents") {
      inspectorPreview?.onBackToAgents?.();
    } else if (id === "maximize") {
      inspectorPreview?.onMaximize();
    } else if (id === "host-pressure" && hostPressure !== null) {
      showThreadHostPressureNote(hostPressure);
    } else if (id === "devices") {
      openDevicePreview();
    } else if (id === "browser") {
      openBrowserPreview();
    } else if (id === "git") {
      if (canUseInspector) toggleInspectorMode("git");
      else navigation.push("GitOverview", { environmentId, threadId });
    } else if (id === "terminal") {
      toggleInspectorMode("terminal");
    } else if (id === "inspector") {
      toggleInspectorMode(activeInspectorMode);
    } else if (id === "files") {
      if (canUseInspector) toggleInspectorMode("files");
      else navigation.push("ThreadFiles", { environmentId, threadId });
    }
  };
  const sendToBot = useCallback(
    async (message: BotChatMessage) => {
      // The outbox uploads files from this phone; the server has the files of a message sent again.
      if ((message.attachments ?? []).length === 0) {
        const { text, context } = message;
        const saved = await enqueueMessage({
          ...threadRef,
          text,
          ...(context === undefined ? {} : { context }),
        });
        if (saved === "saved") showEnd();
        else if (saved === null) {
          alert(
            mNow(msg("Couldn't send")),
            mNow(msg("Your message could not be saved on this phone.")),
          );
        }
        return;
      }
      const result = await sendMessage({ ...threadRef, ...message });
      if (result === null) return;
      alertBotFailure(mNow(msg("Couldn't send")), result, mNow);
      if (result._tag === "Success") showEnd();
    },
    [showEnd, threadRef],
  );
  const [waitingCards] = useState(createWaitingCards);
  const okCards = useBotOkCards(environmentId, showsBotChat ? threadId : null);

  const sideChatsShown = accessory === "side-chats" ? sideChats : pendingSideChats;
  const openThreadReview = useCallback(
    () =>
      canUseInspectorColumn
        ? openInspectorMode("review")
        : navigation.push("ThreadReview", { environmentId, threadId }),
    [canUseInspectorColumn, environmentId, navigation, openInspectorMode, threadId],
  );
  const runHandlersRef = useRef({ stop, resume });
  useLayoutEffect(() => {
    runHandlersRef.current = { stop, resume };
  });
  const stableStop = useCallback(() => runHandlersRef.current.stop(), [runHandlersRef]);
  const stableResume = useCallback(() => runHandlersRef.current.resume(), [runHandlersRef]);
  const composerApprovals =
    userInput === null ? (requests?.approvals ?? NO_APPROVALS) : NO_APPROVALS;
  // The bot's own reply choices, shown under its message, leave no room for a guessed one.
  const offersChoices = bot?.bot.replyChoices !== undefined;
  const composerRun = useMemo(
    () => ({
      controls: runControls,
      userInput: approval === null ? userInput : null,
      approvals: composerApprovals,
      promptSuggestion:
        approval === null && userInput === null && !offersChoices ? promptSuggestion : null,
      onStop: stableStop,
      onResume: stableResume,
      onBackgroundWorkRefusal: showBackgroundWork,
    }),
    [
      approval,
      composerApprovals,
      offersChoices,
      promptSuggestion,
      runControls,
      showBackgroundWork,
      stableResume,
      stableStop,
      userInput,
    ],
  );
  const composerAccessory = useMemo(
    () => (
      <>
        {shell && missingWorkspace ? (
          <MissingWorkspaceCard thread={shell} workspace={missingWorkspace} />
        ) : null}
        {shell ? <ThreadHandoffCard thread={shell} /> : null}
        {showsBotChat ? (
          <BotWaitingCardButton cards={okCards} waitingCards={waitingCards} onJump={leaveEnd} />
        ) : null}
        {/* A bot's chat says it in the row under the message that failed. */}
        {shell && !showsBotChat ? (
          <UsageLimitRecoveryCard
            key={shell.latestRun?.runId}
            thread={shell}
            environmentId={environmentId}
          />
        ) : null}
        <ChildThreadApprovals threadRef={threadRef} />
        {guestShare !== null ? (
          <ThreadGuestShareBar threadRef={threadRef} canOperateThread={canOperate} />
        ) : null}
        {sideChatsShown.length > 0 ? (
          <ThreadSideChatsRow
            sideChats={sideChatsShown}
            onClose={accessory === "side-chats" ? hideAccessory : null}
          />
        ) : null}
        <ThreadRunStopLine threadRef={threadRef} />
        {backgroundTasks.length > 0 ? (
          <BackgroundWorkLines
            threadRef={threadRef}
            canOperate={canOperate}
            showBackground={accessory === "background"}
            onClose={accessory === "background" ? hideAccessory : null}
          />
        ) : null}
        {runStop === null && approval === null && userInput === null ? (
          <ThreadGoalLine threadRef={threadRef} />
        ) : null}
        <QueuedPill target={threadRef} count={runControls.queuedCount} />
        <PendingReviewComments threadRef={threadRef} onOpenReview={openThreadReview} />
        {approval ? (
          <PendingApprovalCard
            key={approval.requestId}
            threadRef={threadRef}
            approval={approval}
            canOperate={canOperate}
          />
        ) : null}
      </>
    ),
    [
      accessory,
      approval,
      backgroundTasks.length,
      canOperate,
      environmentId,
      guestShare,
      hideAccessory,
      leaveEnd,
      missingWorkspace,
      okCards,
      openThreadReview,
      runControls.queuedCount,
      runStop,
      shell,
      showsBotChat,
      sideChatsShown,
      threadRef,
      userInput,
      waitingCards,
    ],
  );

  return (
    <ThreadInspectorPreviewContext.Provider
      value={canUseInspectorColumn ? openInspectorPreview : null}
    >
      {shouldMountInspector ? <SplitInspector config={inspectorConfig} /> : null}
      {/* Native keyboard avoidance: the composer (last child) rides the keyboard, the list gains inset. */}
      <KeyboardInset
        ref={bindInset}
        anchorsToEnd
        endButtonLabel={showsBotChat ? m(msg("Jump to newest")) : m(msg("Scroll to end"))}
        layout={{ flex: 1 }}
        style={{ background: theme.screen }}
      >
        {bot !== null && inspectorPreview === undefined ? (
          <BotThreadBar
            entry={bot}
            connectionStatus={connectionStatus}
            actions={headerActions.filter((action) => BOT_BAR_ACTIONS.has(action.id))}
            onAction={onHeaderAction}
          />
        ) : (
          <NavigationBar
            minimization="automatic"
            title={{
              text: header.title,
              subtitle: header.subtitle,
              ...(titleMenu ? { menu: titleMenu } : {}),
            }}
            {...(inspectorPreview !== undefined
              ? { menu: { title: m(msg("More actions")), items: activityMenuItems } }
              : {
                  menus: [
                    ...(watchMenu === null ? [] : [watchMenu]),
                    {
                      id: "git",
                      title: gitMenu.title,
                      icon: "point.topleft.down.curvedto.point.bottomright.up",
                      items: [
                        ...gitMenu.items,
                        ...threadMenuItems,
                        ...(canUseInspectorColumn ? [] : terminalMenuItems),
                      ],
                    },
                    ...(!canUseInspectorColumn || terminalMenuItems.length === 0
                      ? []
                      : [
                          {
                            id: "terminal",
                            title: m(msg("Terminal")),
                            icon: "terminal",
                            items: terminalMenuItems,
                          },
                        ]),
                  ],
                })}
            {...(headerActions.length === 0
              ? {}
              : {
                  actions: {
                    items: headerActions,
                    onSelect: onHeaderAction,
                  },
                })}
          />
        )}
        <ThreadTimelinePane
          threadRef={threadRef}
          guestShare={guestShare}
          shellPreparing={shell?.runtime?.status === "preparing"}
          hasWorktree={shell?.worktreePath != null}
          syncingMessages={syncingMessages}
          openAtRun={params.botRunId}
          latestRun={latestRun}
          runlessWorkStartedAt={runlessWorkStartedAt}
          activeWorkStartedAt={activeWorkStartedAt}
          hasSubagents={hasSubagents}
          cwd={cwd}
          canQuoteBase={hasComposer && canOperate}
          openAgents={openAgents}
          contentSidesLeft={contentSides.left}
          contentSidesRight={contentSides.right}
          bot={bot}
          showsBotChat={showsBotChat}
          awayFromEnd={awayFromEnd}
          restsAtEnd={restsAtEnd}
          onNewReplies={showNewReplies}
          onReply={hasComposer && canOperate ? replyToMessage : undefined}
          onSend={canOperate ? sendToBot : undefined}
          onStop={canOperate && runControls.interruptibleRunId !== null ? stableStop : undefined}
          okCards={okCards}
          waitingCards={waitingCards}
        />
        {inspectorPreview === undefined && serverBrowserEnabled ? (
          <ThreadBrowserFloat
            environmentId={environmentId}
            threadId={threadId}
            enabled={serverBrowserEnabled}
            onOpen={openBrowserPreview}
          />
        ) : null}
        {isProviderSubagent && shell ? (
          <View
            layout={{
              position: "absolute",
              left: contentSides.left + 12,
              right: contentSides.right + 12,
              bottom: bottomInset + 8,
              gap: 6,
            }}
          >
            <ComposerBackdrop bottom={bottomInset + 8} />
            <ThreadHandoffCard thread={shell} />
            <ChildThreadApprovals threadRef={threadRef} />
            <ProviderSubagentBar
              provider={providerSubagentProvider}
              modelLabel={
                providerSubagentModel?.name ?? formatModelSlugName(shell.modelSelection.model)
              }
              effortLabel={formatModelSelectionEffort(
                shell.modelSelection,
                providerSubagentProvider?.models,
              )}
              environmentId={environmentId}
              status={providerSubagentStatus}
              inspect={
                providerSubagentProvider?.driver === "antigravity"
                  ? { environmentId, threadId }
                  : null
              }
              onOpenParent={
                shell.lineage.parentThreadId === null
                  ? null
                  : () => {
                      const parent = { environmentId, threadId: shell.lineage.parentThreadId! };
                      const state = navigation.getState();
                      if (
                        inspectorPreview === undefined &&
                        threadLinkStep(state.routes, state.index, parent) === "pop"
                      ) {
                        navigation.goBack();
                        return;
                      }
                      navigation.push("Thread", { ...parent, title: "", subtitle: "" });
                    }
              }
            />
          </View>
        ) : handoffClosesComposer && shell ? (
          <View
            layout={{
              position: "absolute",
              left: contentSides.left + 12,
              right: contentSides.right + 12,
              bottom: bottomInset + 8,
              gap: 6,
            }}
          >
            <ComposerBackdrop bottom={bottomInset + 8} />
            <ThreadHandoffCard thread={shell} />
          </View>
        ) : (
          <Composer
            threadRef={threadRef}
            bottomInset={bottomInset}
            workspaceMissing={missingWorkspace !== null}
            run={composerRun}
            {...(composerBotChat === undefined ? {} : { botChat: composerBotChat })}
            onBotChatSend={showEnd}
            accessory={composerAccessory}
          />
        )}
      </KeyboardInset>
    </ThreadInspectorPreviewContext.Provider>
  );
}

interface ThreadTimelinePaneProps {
  readonly threadRef: ScopedThreadRef;
  readonly guestShare: ReturnType<typeof useThreadGuestShare>;
  readonly shellPreparing: boolean;
  readonly hasWorktree: boolean;
  readonly syncingMessages: boolean;
  /** The run a bot's chat opens at. */
  readonly openAtRun: RunId | undefined;
  readonly latestRun: ThreadFeedLatestRun | null;
  readonly runlessWorkStartedAt: string | null;
  readonly activeWorkStartedAt: string | null;
  readonly hasSubagents: boolean;
  readonly cwd: string | null;
  readonly canQuoteBase: boolean;
  readonly openAgents: () => void;
  readonly contentSidesLeft: number;
  readonly contentSidesRight: number;
  /** The bot whose thread this is. */
  readonly bot: EnvironmentBot | null;
  /** Its thread reads as a chat unless the user asked to see its work. */
  readonly showsBotChat: boolean;
  /** The reader has scrolled up, so a bot's new replies are counted for the way back down. */
  readonly awayFromEnd: boolean;
  readonly restsAtEnd: () => boolean;
  readonly onNewReplies: (count: number) => void;
  readonly onReply: BotChat["onReply"];
  readonly onSend: BotChat["onSend"];
  readonly onStop: BotChat["onStop"];
  /** Its "needs your OK" cards, oldest first. */
  readonly okCards: ReadonlyArray<BotOkCard>;
  readonly waitingCards: WaitingCards;
}

/** Rows newer than this animate in; older ones were only late to load. */
const ARRIVED_WITHIN_MS = 10_000;

// About a phone's height of chat; rows are measured only once they show.
function fillsScreen(rows: ReadonlyArray<BotChatRow>): boolean {
  const characters = rows.reduce(
    (total, row) =>
      total +
      (row.type === "message" ? row.message.text.length : 0) +
      (row.type === "sent-message" ? row.text.length : 0),
    0,
  );
  return rows.length >= 10 || characters >= 900;
}

/** When the user last looked at this thread before now, each time it comes to the front. */
function useVisitBeforeOpening(threadRef: ScopedThreadRef) {
  const viewing = useBotScreenActive();
  const read = () => {
    const lastVisitedAt = appAtomRegistry.get(
      environmentThreadShells.quietThreadShellAtom(threadRef),
    )?.lastVisitedAt;
    return lastVisitedAt == null ? null : { lastVisitedAt, at: new Date().toISOString() };
  };
  const [opened, setOpened] = useState(() => ({ viewing, wasViewed: viewing, visit: read() }));
  if (opened.viewing !== viewing) {
    // Mounting records a visit, so the first time in front keeps what was read before that.
    setOpened(({ visit, wasViewed }) => ({
      viewing,
      wasViewed: true,
      visit: viewing && wasViewed ? read() : visit,
    }));
  }
  return opened.visit;
}

const NOT_CATCHING_UP_ATOM = Atom.make(false);

/**
 * Isolated timeline sibling so tool updates and fold/row toggles never re-render
 * ThreadScreen's NavigationBar, inspector pane closures, or Composer. Streamed assistant
 * and reasoning deltas stay inside their individual rows via assistantMessageTextAtom
 * and reasoningTextAtom.
 */
const ThreadTimelinePane = memo(function ThreadTimelinePane(props: ThreadTimelinePaneProps) {
  const {
    threadRef,
    guestShare,
    shellPreparing,
    hasWorktree,
    syncingMessages,
    openAtRun,
    latestRun,
    runlessWorkStartedAt,
    activeWorkStartedAt,
    hasSubagents,
    cwd,
    canQuoteBase,
    openAgents,
    contentSidesLeft,
    contentSidesRight,
    bot,
    awayFromEnd,
    restsAtEnd,
    onNewReplies,
    onReply,
    onSend,
    onStop,
    okCards,
    waitingCards,
  } = props;
  const projection =
    useAtomValue(environmentThreadDetails.quietThreadAtom(threadRef))?.projection ?? null;
  const { environmentId, threadId } = threadRef;
  const activeAgentCount = useAtomValue(threadActiveAgentCountAtom(threadRef));
  const workflowAgents = useAtomValue(environmentThreadDetails.workflowAgentCountsAtom(threadRef));
  const theme = useTheme();
  const m = useMessages();
  const locale = useLocale();
  const embedWidth = useTimelineEmbedWidth();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();

  const threadItems = useAtomValue(
    environmentThreadDetails.isolatedTimelineVisibleTurnItemsAtom(threadRef),
  );
  // In a bot's thread, the prompts that woke it and the runs it kept quiet stay out of view.
  const hiddenRuns = useBotHiddenRuns(bot === null ? null : threadRef);
  const items = useMemo(
    () => visibleBotTurnItems(threadItems, hiddenRuns),
    [threadItems, hiddenRuns],
  );
  const chatBot = props.showsBotChat ? bot : null;
  const sessionStarts = useBotSessionStarts(
    chatBot === null ? null : environmentId,
    chatBot?.bot.id ?? null,
  );
  const endedSessions = useEndedBotSessions(
    chatBot === null ? null : environmentBotKey(environmentId, chatBot.bot.id),
  );
  const chatStartedAt = useAtomValue(
    environmentThreadShells.quietThreadShellAtom(threadRef),
    (shell) => shell?.createdAt ?? null,
  );
  const botCare = useBotCare(environmentId);
  const canRetryRuns =
    useAtomValue(serverEnvironment.retryBotRun.permissionAtom(environmentId)) && botCare;
  const lastVisit = useVisitBeforeOpening(threadRef);
  const botNotes = useBotThreadNotes(threadRef).notes;
  const [chosenJump, setJump] = useState<{
    readonly type: "botReply" | "botUser" | "botExtra";
    readonly key: string;
    readonly flash: number;
    /** The user's newest message then; sending another goes back to the end. */
    readonly lastSentId: MessageId | undefined;
  } | null>(null);
  const windowsHost =
    useAtomValue(serverEnvironment.configValueAtom(environmentId))?.environment.platform.os ===
    "windows";
  const windowsDrivePaths = useAtomValue(
    serverEnvironment.configValueAtom(environmentId),
    (config) => config?.environment.capabilities.windowsDrivePaths,
  );
  const {
    hasMoreHistory,
    loading: historyLoading,
    error: historyError,
  } = useAtomValue(environmentThreadDetails.historyAtom(threadRef));
  const threadError = useAtomValue(environmentThreadDetails.errorAtom(threadRef));
  const loadError =
    projection === null && threadError !== null ? threadErrorText(threadError, m) : null;
  const toolCallVisibility = useAtomValue(preferencesAtom, (p) => p.toolCallVisibility);
  const foldBackgroundUpdates = useAtomValue(preferencesAtom, (p) => p.foldBackgroundUpdates);
  const openAtLastUserMessage = useAtomValue(
    preferencesAtom,
    (p) => p.openThreadsAtLastUserMessage,
  );
  const childThreadInputs = useAtomValue(environmentThreadShells.childThreadInputsAtom(threadRef));
  const pendingGuestMessages = useMemo(
    () => guestShare?.messages.filter((message) => message.status === "pending") ?? [],
    [guestShare],
  );
  const lifecycle = useThreadLifecycle(threadRef);
  const [feedCache] = useState(() => acquireThreadFeedCache(threadRef));
  const [foldExpansionState, setFoldExpansionState] = useState(INITIAL_RUN_FOLD_EXPANSION_STATE);
  const [foldExpansion] = useState(() =>
    createRunFoldExpansionController({
      loadAnchor: async (workAnchorId) => {
        const result = await runAtomCommand(
          appAtomRegistry,
          threadEnvironment.loadEarlierHistory,
          {
            environmentId: threadRef.environmentId,
            input: { threadId: threadRef.threadId, workAnchorId },
          },
          { reportFailure: false },
        );
        return result._tag === "Success" && result.value._tag !== "error";
      },
      onStateChange: setFoldExpansionState,
    }),
  );
  useEffect(() => {
    foldExpansion.activate();
    return () => foldExpansion.dispose();
  }, [foldExpansion]);
  // What this chat has listed since it opened, so only a message that arrives meanwhile moves in.
  const knownRowsRef = useRef(new Set<string>());
  const openedRef = useRef(false);
  const openAtRunRef = useRef(openAtRun);
  const leftEndAtRef = useRef<string | null>(null);
  const threadKey = scopedThreadKey(threadRef);
  const jumpId = useSyncExternalStore(subscribeThreadMessageJump, () =>
    pendingThreadMessageJump(threadKey),
  );
  // Read only for a jump, so a plain open does not rebuild the rows when its sync answers.
  const catchingUp = useAtomValue(
    jumpId === null ? NOT_CATCHING_UP_ATOM : environmentThreadDetails.catchingUpAtom(threadRef),
  );
  const [jumpAnchor, setJumpAnchor] = useState<JumpAnchor | null>(null);
  const revealedMessageId = jumpId ?? jumpAnchor?.sourceId ?? null;
  const [expandedGroups, setExpandedGroups] = useState<ReadonlySet<string>>(new Set());
  const [expandedRows, setExpandedRows] = useState<ReadonlySet<string>>(new Set());
  // Latched from the first rows: the user message the thread opens at, or null for its end.
  const [openAnchorKey, setOpenAnchorKey] = useState<string | null | undefined>(() =>
    openAtLastUserMessage ? undefined : null,
  );
  const [rows] = useState(
    () =>
      new ListDataSource<Rows>({
        isContentEqualByType: {
          ...(Object.fromEntries(ENTRY_CELL_TYPES.map((type) => [type, sameEntryRow])) as Record<
            EntryCellType,
            typeof sameEntryRow
          >),
          history: sameHistoryRow,
          worktreeSetup: sameWorktreeSetupRow,
          pendingGuest: samePendingGuestRow,
          botReply: sameBotMessageRow,
          botUser: sameBotMessageRow,
          botExtra: sameBotExtraRow,
          mergeBack: () => true,
          lifecycle: (left, right) => left.data.lifecycle === right.data.lifecycle,
        },
      }),
  );

  const pendingMessage = useAtomValue(threadPendingMessageAtom(scopedThreadKey(threadRef)));
  const queuedCount = useAtomValue(environmentThreadDetails.queuedCountAtom(threadRef));
  // A message on its way is already taking the merged context along.
  const sendsInFlight = useAtomValue(threadSendsInFlightAtom(scopedThreadKey(threadRef)));
  const mergeBackPending =
    queuedCount === 0 &&
    pendingMessage === null &&
    sendsInFlight === 0 &&
    hasPendingMergeBack(threadId, projection?.contextTransfers);
  const outboxEntry = useMemo(
    () => (pendingMessage === null ? null : pendingMessageEntry(pendingMessage)),
    [pendingMessage],
  );
  const userMessages = useMemo(() => {
    const sent: Array<{ readonly id: MessageId; readonly createdAt: string }> = [];
    for (const { item } of items) {
      if (item.type !== "user_message") continue;
      sent.push({
        id: item.messageId,
        createdAt: DateTime.formatIso(item.startedAt ?? item.updatedAt),
      });
    }
    return sent;
  }, [items]);
  const outgoingMessages = useAtomValue(outgoingMessagesAtom(scopedThreadKey(threadRef)));
  const projectedMessages = projection?.messages;
  // One the server queues has no item until its run starts, and none at all when it is cancelled.
  const listedMessageIds = useMemo(
    () =>
      outgoingMessages.length === 0
        ? NO_MESSAGE_IDS
        : new Set([...userMessages, ...(projectedMessages ?? [])].map((message) => message.id)),
    [outgoingMessages, projectedMessages, userMessages],
  );
  const outgoing = useMemo(
    () =>
      outgoingMessages.flatMap((message): OutgoingRow[] =>
        listedMessageIds.has(message.messageId)
          ? []
          : [{ message, entry: outgoingFeedEntry(message, m) }],
      ),
    [listedMessageIds, m, outgoingMessages],
  );
  useEffect(() => {
    if (outgoing.length < outgoingMessages.length) retireSentMessages(listedMessageIds);
  }, [listedMessageIds, outgoing, outgoingMessages]);
  const lastSentId = userMessages.at(-1)?.id;
  const jump = chosenJump?.lastSentId === lastSentId ? chosenJump : null;
  // The outbox retires its stand-in once the thread list counts the message, which lands before
  // this thread's own detail does; keep showing it until the detail lists a message too.
  const listsMessage = userMessages.length > 0;
  const [heldEntry, setHeldEntry] = useState(outboxEntry);
  if (listsMessage ? heldEntry !== null : outboxEntry !== null && heldEntry !== outboxEntry) {
    setHeldEntry(listsMessage ? null : outboxEntry);
  }
  const pendingEntry = listsMessage ? null : (outboxEntry ?? heldEntry);
  const retryablePreparation = useMemo(
    () =>
      projection !== null &&
      workspacePreparationRetryRunIds(projection.runs, projection.turnItems).size > 0,
    [projection],
  );
  const { visible: worktreeSetupSnapshot } = useWorktreeSetup({
    environmentId,
    threadId,
    preparing: latestRun?.status === "preparing" || shellPreparing,
    hasWorktree,
    retryablePreparation,
    runs: projection?.runs ?? [],
    userMessages,
  });
  const setupTurnStarted = latestRun?.startedAt != null;
  const worktreeSetupProps = useMemo<WorktreeSetupCardProps | null>(
    () =>
      worktreeSetupSnapshot === null
        ? null
        : {
            environmentId,
            snapshot: worktreeSetupSnapshot,
            turnStarted: setupTurnStarted,
            onCancel: () =>
              void runAtomCommand(
                appAtomRegistry,
                vcsEnvironment.cancelWorktreeSetup,
                { environmentId, input: { threadId } },
                { reportFailure: false },
              ),
            onWorkLocally: null,
          },
    [worktreeSetupSnapshot, setupTurnStarted, environmentId, threadId],
  );
  const preparingWorktree =
    worktreeSetupProps === null && (latestRun?.status === "preparing" || shellPreparing);

  useEffect(() => {
    syncWorktreeSetupDetails(worktreeSetupProps);
  }, [worktreeSetupProps]);

  const prewarmedEntriesRef = useRef<{
    readonly environmentId: string;
    readonly threadId: string;
    readonly embedWidth: number;
    readonly theme: Theme;
    readonly m: MessageResolver;
    readonly typographyKey: string;
    readonly windowsDrivePaths: boolean | undefined;
    readonly entries: ReadonlyMap<string, string>;
  } | null>(null);

  // The native List owns its rows outside React; the feed builder reuses its unchanged prefix.
  useEffect(() => {
    let cancelled = false;
    let prewarmTimer: ReturnType<typeof setTimeout> | undefined;
    const updateRows = () => {
      const feed = buildThreadFeed(items, {
        ...(projection ? { attempts: projection.attempts, nodes: projection.nodes } : {}),
        cache: feedCache,
        resolve: m,
        locale,
      });
      const runlessWorkActive = runlessWorkStartedAt !== null;
      const chatMessages = chatBot === null ? [] : botChatMessages(feed);
      const chatRows =
        chatBot === null
          ? null
          : withBotNotes(
              deriveBotChatRows({
                feed:
                  outgoing.length === 0 ? feed : [...feed, ...outgoing.map(({ entry }) => entry)],
                latestRun,
                okCards,
                sessions: sessionStarts,
                extras: botChatExtras({
                  recentRuns: chatBot.bot.recentRuns,
                  sessions: endedSessions,
                  turnItems: items,
                  messages: chatMessages,
                  since: hasMoreHistory ? (chatMessages[0]?.createdAt ?? null) : chatStartedAt,
                  opened: lastVisit,
                  canRetryRuns,
                }),
                choices: botReplyChoicesShown({
                  bot: chatBot.bot,
                  latestRun,
                  canSend: onSend !== undefined && outgoing.length === 0,
                }),
                environmentId,
              }),
              botNotes,
            );
      // A thread's first turn has nothing above to fill the screen with once its work folds away.
      const { expandedRuns, failedAnchorsByRun } =
        foldExpansion.syncLatestRun(
          latestRun,
          () => !restsAtEnd() || !(hasMoreHistory || feedHasEarlierTurn(feed, latestRun)),
        ) ?? foldExpansionState;
      const presented =
        chatRows !== null
          ? NO_FEED_ENTRIES
          : deriveThreadFeedPresentation(
              feed,
              latestRun,
              expandedRuns,
              expandedGroups,
              worktreeSetupProps !== null && !setupTurnStarted ? null : activeWorkStartedAt,
              runlessWorkActive,
              feedCache,
              {
                toolCallVisibility,
                foldBackgroundUpdates,
                revealedMessageId,
                windowsHost,
                cutOffRun: cutOffRun(
                  hasMoreHistory ? items[0]?.item : undefined,
                  projection?.runs ?? [],
                ),
                hasSubagents,
                activeAgentCount,
                workflowAgents,
                environmentId,
                childThreadInputs,
              },
              m,
              locale,
            );
      foldExpansion.syncPresentedFolds(presented);
      const unsettledRunId = threadFeedRunIsUnsettled(latestRun) ? latestRun.runId : null;
      const failedRunIds = failedFeedRunIds(feed, latestRun, feedCache);
      const terminalAnswers = terminalAnswerIds(feed);
      const showSetupFoldChip =
        worktreeSetupProps !== null &&
        worktreeSetupHandedOff(worktreeSetupProps) &&
        worktreeSetupProps.snapshot.phase === "running";
      const setupFoldRowId = showSetupFoldChip
        ? presented.find((entry) => entry.type === "run-fold" && entry.workingSince !== undefined)
            ?.id
        : undefined;
      const setupAnchorIndex = resolveWorktreeSetupAnchorIndex(
        presented,
        worktreeSetupProps !== null && worktreeSetupHandedOff(worktreeSetupProps)
          ? worktreeSetupProps.snapshot
          : null,
      );

      const toRow = (
        entry: ThreadFeedEntry,
        previous: ThreadFeedEntry | undefined,
      ): ListItem<Rows> => {
        const message = entry.type === "message" ? entry.message : null;
        const continuesSteer =
          message !== null &&
          message.role === "user" &&
          previous?.type === "message" &&
          resolveUserMessageGrouping(message, previous.message, undefined).continuesSteer;
        const showAssistantMeta =
          message !== null &&
          message.role === "assistant" &&
          terminalAnswers.has(message.id) &&
          !feedReplyIsInProgress(message, { unsettledRunId, runlessWorkActive }) &&
          !(message.runId !== null && failedRunIds.has(message.runId));
        const compactionActive =
          entry.type === "activity-group" &&
          isContextCompactionActivityGroup(entry) &&
          unsettledRunId !== null &&
          entry.runId === unsettledRunId &&
          entry.activities[0]?.projectedItem.item.status === "running";
        return {
          type: entryCellType(entry),
          key: entry.id,
          data: {
            entry,
            expandedRowIds: expandedIdsForEntry(entry, expandedRows),
            showAssistantMeta,
            compactionActive,
            ...(continuesSteer ? { continuesSteer } : {}),
            foldLoadFailed: isRunFoldLoadFailed(entry, failedAnchorsByRun),
            dimmed: syncingMessages,
            ...(entry.id === setupFoldRowId ? { worktreeSetupFold: worktreeSetupProps } : {}),
          },
        };
      };

      const listed: Array<ListItem<Rows>> =
        chatRows === null
          ? []
          : botChatItems(chatRows, {
              toRow: (entry) => toRow(entry, undefined),
              expandedRows,
              jump,
              outgoing,
            });
      if (chatRows !== null && projection !== null && openAtRunRef.current !== undefined) {
        const target = listed.findLast((item) => botRowRunId(item) === openAtRunRef.current);
        // The saved chat can be older than the run, so it is looked for until the chat is in step.
        if (target !== undefined || !syncingMessages) openAtRunRef.current = undefined;
        if (target?.type === "botReply" || target?.type === "botExtra") {
          openedRef.current = true;
          setJump({ type: target.type, key: target.key, flash: markFlash(), lastSentId });
          return;
        }
      }
      if (chatRows !== null && projection !== null && !openedRef.current) {
        const newAt = chatRows.findIndex((row) => row.id === "bot-new");
        // Opens at the first new message when there is more than a screen of them. The anchor
        // reaches the list before its first rows, so it never paints the end first.
        if (newAt >= 0 && jump === null && fillsScreen(chatRows.slice(newAt))) {
          openedRef.current = true;
          setJump({ type: "botExtra", key: "bot-new", flash: 0, lastSentId });
          return;
        }
      }
      if (chatRows !== null) {
        const known = knownRowsRef.current;
        const lately = Date.now() - ARRIVED_WITHIN_MS;
        for (const row of chatRows) {
          if (known.has(row.id)) continue;
          known.add(row.id);
          if (
            openedRef.current &&
            (row.type === "message" || row.type === "sent-message") &&
            Date.parse(row.createdAt) > lately
          ) {
            markRowEntering(row.id);
          }
        }
        if (projection !== null) openedRef.current = true;
        const newest = chatRows.reduce(
          (latest, row) => (row.createdAt > latest ? row.createdAt : latest),
          "",
        );
        leftEndAtRef.current = awayFromEnd ? (leftEndAtRef.current ?? newest) : null;
        onNewReplies(
          leftEndAtRef.current === null ? 0 : newBotReplyCount(chatRows, leftEndAtRef.current),
        );
      }
      let nextNote = 0;
      const pushNotesUntil = (createdAt: string | null) => {
        if (chatRows !== null) return;
        for (let note = botNotes[nextNote]; note !== undefined; note = botNotes[nextNote]) {
          if (createdAt !== null && note.createdAt > createdAt) return;
          const id = `bot-note:${note.id}`;
          listed.push({
            type: "botExtra",
            key: id,
            data: { row: { type: "bot-note", id, createdAt: note.createdAt, note }, flash: 0 },
          });
          nextNote += 1;
        }
      };
      for (let index = 0; index < presented.length; index += 1) {
        const entry = presented[index]!;
        if (entry.createdAt !== "") pushNotesUntil(entry.createdAt);
        // The worktree setup card sits between two messages, so the second starts a group of its own.
        const previous = index - 1 === setupAnchorIndex ? undefined : presented[index - 1];
        for (const row of listedEntries(entry)) listed.push(toRow(row, previous));
        if (index === setupAnchorIndex && (worktreeSetupProps !== null || preparingWorktree)) {
          listed.push({
            type: "worktreeSetup",
            key: `worktree-setup:${threadId}`,
            data: { setup: worktreeSetupProps, chipCarried: setupFoldRowId !== undefined },
          });
        }
      }
      pushNotesUntil(null);
      if (setupAnchorIndex < 0 && (worktreeSetupProps !== null || preparingWorktree)) {
        listed.push({
          type: "worktreeSetup",
          key: `worktree-setup:${threadId}`,
          data: { setup: worktreeSetupProps, chipCarried: setupFoldRowId !== undefined },
        });
      }
      if (pendingEntry !== null && presented.length === 0 && listed.length === 0) {
        listed.unshift({
          type: "user-message",
          key: pendingEntry.id,
          data: {
            entry: pendingEntry,
            expandedRowIds: NO_EXPANDED_ROWS,
            showAssistantMeta: false,
            compactionActive: false,
          },
        });
        if (loadError !== null) {
          listed.splice(1, 0, {
            type: "history",
            key: "load-error",
            data: {
              loading: false,
              error: `${m(msg("Could not load conversation"))}\n${loadError}`,
              hasMore: false,
              messagesOnly: false,
            },
          });
        }
      }
      if (hasMoreHistory || historyError !== null) {
        listed.unshift({
          type: "history",
          key: "history",
          data: {
            loading: historyLoading,
            error: historyError === null ? null : threadErrorText(historyError, m),
            hasMore: hasMoreHistory,
            messagesOnly: chatRows !== null,
          },
        });
      }
      if (mergeBackPending) {
        listed.push({ type: "mergeBack", key: `merge-back:${threadId}`, data: null });
      }
      for (const pending of pendingGuestMessages) {
        listed.push({
          type: "pendingGuest",
          key: `pending-guest:${pending.id}`,
          data: {
            guestName: guestShare?.guestName ?? m(msg("Guest")),
            message: pending,
          },
        });
      }
      if (lifecycle !== null && projection !== null) {
        listed.push({
          type: "lifecycle",
          key: `lifecycle:${threadId}`,
          data: { threadRef, lifecycle },
        });
      }

      const lastUserMessage = listed.findLast((item) => item.type === "user-message");
      // Setup and pending rows can arrive before the feed; only its own rows decide the anchor.
      if (openAnchorKey === undefined && presented.length > 0) {
        const anchor = openAtLastUserMessage ? lastUserMessage : undefined;
        // The first rows decide the opening anchor once.
        setOpenAnchorKey(anchor?.key ?? null);
        // The anchor reaches the list before its first rows, so it never paints the end first.
        if (anchor) return;
      } else if (
        typeof openAnchorKey === "string" &&
        lastUserMessage !== undefined &&
        lastUserMessage.key !== openAnchorKey
      ) {
        // A message sent after opening takes the anchor, so its turn comes into view.
        setOpenAnchorKey(lastUserMessage.key);
      }
      if (jumpId !== null) {
        const chatRow = listed.find(
          (item) =>
            (item.type === "botReply" || item.type === "botUser") &&
            threadFeedEntryMatchesSource(item.data.entry, jumpId),
        );
        const step = threadMessageJumpStep({
          sourceId: jumpId,
          feed,
          presented,
          latestRun,
          display: { toolCallVisibility, foldBackgroundUpdates, hasSubagents },
        });
        if (chatRow?.type === "botReply" || chatRow?.type === "botUser") {
          setJump({ type: chatRow.type, key: chatRow.key, flash: markFlash(), lastSentId });
          finishThreadMessageJump(threadKey);
        } else if (step._tag === "show") {
          const { id: key } = step.entry;
          setOpenAnchorKey(null);
          setJumpAnchor((previous) => ({
            type: entryCellType(step.entry),
            key,
            // The list only moves for a changed anchor, so a repeated jump to one row must differ.
            alignment: previous?.key === key && previous.alignment === 0 ? 0.001 : 0,
            sourceId: jumpId,
            lastUserMessageKey: lastUserMessage?.key,
          }));
          finishThreadMessageJump(threadKey);
        } else if (step._tag === "unfold") {
          foldExpansion.toggle(step.fold.runId, step.fold.deferredWorkItemIds);
        } else if (step._tag === "load" && (projection === null || historyLoading)) {
          // The rows that arrive run this again.
        } else if (
          step._tag === "load" &&
          historyError === null &&
          (hasMoreHistory || items.some((row) => row.item.deferredWork?.deferredTurn === true))
        ) {
          void runAtomCommand(appAtomRegistry, threadEnvironment.loadEarlierHistory, {
            environmentId,
            input: { threadId, throughEntryId: jumpId },
          });
        } else if (step._tag === "load" && catchingUp) {
          // The message can be newer than the saved copy on screen, so let the thread catch up first.
        } else {
          finishThreadMessageJump(threadKey);
        }
      } else if (jumpAnchor !== null && lastUserMessage?.key !== jumpAnchor.lastUserMessageKey) {
        // A sent message takes the view back from the jump.
        setJumpAnchor(null);
        if (openAtLastUserMessage && lastUserMessage) setOpenAnchorKey(lastUserMessage.key);
      }
      const schedulePrewarm = () => {
        if (embedWidth <= 0) return;
        // Defer markdown prewarm past the push animation so JS link scans don't compete with open.
        prewarmTimer = setTimeout(() => {
          if (cancelled) return;
          const typographyKey = appAtomRegistry.get(appearanceTypographyAtom).key;
          const previous = prewarmedEntriesRef.current;
          const previousEntries =
            previous !== null &&
            previous.environmentId === environmentId &&
            previous.threadId === threadId &&
            previous.embedWidth === embedWidth &&
            previous.theme === theme &&
            previous.m === m &&
            previous.typographyKey === typographyKey &&
            previous.windowsDrivePaths === windowsDrivePaths
              ? previous.entries
              : null;
          const nextEntries = new Map<string, string>();
          let prewarmed = 0;
          const drawn = chatRows ?? presented;
          for (let index = drawn.length - 1; index >= 0 && prewarmed < 32; index -= 1) {
            const entry = drawn[index]!;
            const text =
              entry.type === "message" &&
              entry.message.role === "assistant" &&
              !entry.message.streaming
                ? entry.message.text
                : entry.type === "sent-message"
                  ? entry.text
                  : null;
            if (text === null || text.trim().length === 0) continue;
            nextEntries.set(entry.id, text);
            prewarmed += 1;
            if (previousEntries?.get(entry.id) !== text) {
              prewarmMarkdown(text, theme, m, {
                splitImages: true,
                width: embedWidth,
                windowsDrivePaths,
              });
            }
          }
          prewarmedEntriesRef.current = {
            environmentId,
            threadId,
            embedWidth,
            theme,
            m,
            typographyKey,
            windowsDrivePaths,
            entries: nextEntries,
          };
        }, 450);
      };
      // Retaining row versions alone still queues a UIKit snapshot.
      if (
        rows.itemCount !== listed.length ||
        listed.some((item, index) => !sameRow(rows.getItem(index), item))
      ) {
        rows.replaceData(listed);
        waitingCards.moved();
      }
      schedulePrewarm();
    };
    // Rows wait for a scroll to end, so building them waits too.
    if (rows.itemCount > 0 && isListScrolling()) {
      void waitForScrollIdle().then(() => {
        if (!cancelled) updateRows();
      });
    } else {
      updateRows();
    }
    return () => {
      cancelled = true;
      if (prewarmTimer !== undefined) clearTimeout(prewarmTimer);
    };
  }, [
    activeWorkStartedAt,
    awayFromEnd,
    botNotes,
    canRetryRuns,
    chatBot,
    chatStartedAt,
    endedSessions,
    jump,
    lastSentId,
    lastVisit,
    okCards,
    onSend,
    waitingCards,
    onNewReplies,
    sessionStarts,
    catchingUp,
    embedWidth,
    environmentId,
    expandedGroups,
    expandedRows,
    feedCache,
    foldExpansion,
    foldExpansionState,
    guestShare?.guestName,
    hasMoreHistory,
    childThreadInputs,
    hasSubagents,
    activeAgentCount,
    workflowAgents,
    historyError,
    historyLoading,
    items,
    jumpAnchor,
    jumpId,
    openAnchorKey,
    openAtLastUserMessage,
    outgoing,
    latestRun,
    lifecycle,
    loadError,
    locale,
    m,
    mergeBackPending,
    pendingEntry,
    pendingGuestMessages,
    preparingWorktree,
    projection,
    restsAtEnd,
    revealedMessageId,
    rows,
    runlessWorkStartedAt,
    setupTurnStarted,
    syncingMessages,
    theme,
    threadId,
    threadKey,
    threadRef,
    toolCallVisibility,
    foldBackgroundUpdates,
    windowsDrivePaths,
    windowsHost,
    worktreeSetupProps,
  ]);

  const jumpTo = useCallback(
    (messageId: MessageId) => {
      for (let index = 0; index < rows.itemCount; index += 1) {
        const item = rows.getItem(index);
        if (item.type !== "botReply" && item.type !== "botUser") continue;
        const { entry } = item.data;
        // A sent message has no message id, so a reply to it names its tool item.
        const id = entry.type === "message" ? entry.message.id : entry.itemId;
        if (String(id) !== String(messageId)) continue;
        const { type, key } = item;
        setJump({ type, key, flash: markFlash(), lastSentId });
        return;
      }
    },
    [lastSentId, rows],
  );
  const cardWaits = okCards.some((card) => card.status === "pending");
  useEffect(() => {
    if (!cardWaits) return;
    return waitingCards.onJump((cardId) =>
      setJump({ type: "botExtra", key: `bot-ok:${cardId}`, flash: markFlash(), lastSentId }),
    );
  }, [cardWaits, lastSentId, waitingCards]);
  // Rows change in an effect, so the chat's rows draw once more after the chat is left.
  const [lastChatBot, setLastChatBot] = useState(chatBot);
  if (chatBot !== null && chatBot !== lastChatBot) setLastChatBot(chatBot);
  const botChat = useMemo<BotChat | null>(
    () =>
      lastChatBot === null
        ? null
        : { entry: lastChatBot, waitingCards, onReply, onSend, onStop, onJump: jumpTo },
    [jumpTo, lastChatBot, onReply, onSend, onStop, waitingCards],
  );

  const workRowCopyRef = useRef<WorkRowCopyCoordinator | null>(null);
  useEffect(() => () => workRowCopyRef.current?.cancel(), []);
  useEffect(
    () => navigation.addListener("blur", () => workRowCopyRef.current?.cancel()),
    [navigation],
  );
  useEffect(() => subscribeClipboardWriteStart(() => workRowCopyRef.current?.cancel()), []);

  const quoteLocked = useComposerQuoteLocked(threadRef);
  const canQuote = canQuoteBase && !quoteLocked;

  // Apart from `canQuote`, whose changes would redraw every reply for it.
  const renderTemplate = useMemo<TimelineActions["renderTemplate"]>(
    () =>
      canQuoteBase
        ? (template) => (
            <ArtifactTemplateCard
              template={template}
              onUse={() => appendComposerTemplate(threadRef, template)}
            />
          )
        : renderArtifactTemplate,
    [canQuoteBase, threadRef],
  );

  const actions = useMemo<TimelineActions>(
    () => ({
      threadRef,
      workspaceRoot: cwd,
      canQuote,
      canQuoteBase,
      onQuote: (citation) => insertComposerCitation(threadRef, citation),
      renderTemplate,
      copyWorkRow: (request, onCopied) => {
        let coordinator = workRowCopyRef.current;
        if (coordinator === null) {
          coordinator = createWorkRowCopyCoordinator({ onCopyStart: notifyClipboardWriteStart });
          workRowCopyRef.current = coordinator;
        }
        void coordinator.copy({
          ...request,
          resolve: mNow,
          fetchTurnItem: async (input, signal) => {
            const atom = orchestrationEnvironment.turnItem({ environmentId, input });
            const result = await executeAtomQuery(appAtomRegistry, atom, {
              label: atom.label?.[0] ?? "turn-item",
              reportFailure: false,
              signal,
            });
            return result._tag === "Success" ? result.value.item : null;
          },
          onCopy: (rowId, value) => {
            copyText(value);
            onCopied?.(rowId);
          },
        });
      },
      toggleRow: (rowId, groupId) => {
        setExpandedRows((current) => toggled(current, rowId));
        // A lone call stands in for its group: they open and close together.
        if (groupId !== undefined) setExpandedGroups((current) => toggled(current, groupId));
      },
      toggleGroup: (groupId) => setExpandedGroups((current) => toggled(current, groupId)),
      openAgents,
      toggleFold: (runId, deferredWorkItemIds) => foldExpansion.toggle(runId, deferredWorkItemIds),
      loadEarlier: () =>
        void runAtomCommand(appAtomRegistry, threadEnvironment.loadEarlierHistory, {
          environmentId,
          input: { threadId },
        }),
    }),
    [
      canQuote,
      canQuoteBase,
      cwd,
      environmentId,
      foldExpansion,
      openAgents,
      renderTemplate,
      threadId,
      threadRef,
    ],
  );

  const timeline = useMemo(
    () => (
      <List
        dataSource={rows}
        renderers={renderers}
        estimatedItemSize={140}
        {...(jump !== null
          ? // The list ignores an anchor it already has, so a second jump to a row nudges it.
            {
              anchorItem: {
                type: jump.type,
                key: jump.key,
                alignment: jump.flash === 0 ? 0.05 : 0.4 + (jump.flash % 2) * 0.001,
              },
            }
          : jumpAnchor
            ? { anchorItem: jumpAnchor }
            : openAnchorKey
              ? { anchorItem: { type: "user-message" as const, key: openAnchorKey } }
              : {})}
        {...(cardWaits ? { onScroll: waitingCards.moved } : {})}
        // UIKit insets top/bottom safe area; KeyboardInset covers the composer up to its top edge.
        contentPadding={{
          left: contentSidesLeft,
          right: contentSidesRight,
          top: 8,
          bottom: 16,
        }}
        layout={{ flex: 1 }}
      />
    ),
    [
      rows,
      jump,
      jumpAnchor,
      openAnchorKey,
      cardWaits,
      waitingCards,
      contentSidesLeft,
      contentSidesRight,
    ],
  );

  const showEmptyPlaceholder =
    projection !== null &&
    items.length === 0 &&
    !preparingWorktree &&
    worktreeSetupProps === null &&
    activeWorkStartedAt === null &&
    pendingGuestMessages.length === 0 &&
    pendingEntry === null &&
    outgoing.length === 0 &&
    !historyLoading &&
    !hasMoreHistory;

  return (
    <TimelineContext.Provider value={actions}>
      <BotChatContext.Provider value={botChat}>
        {timeline}
        {loadError !== null && pendingEntry === null ? (
          <ThreadPlaceholder
            title={m(msg("Could not load conversation"))}
            detail={loadError}
            left={contentSidesLeft}
            right={contentSidesRight}
          />
        ) : null}
        {!showEmptyPlaceholder ? null : chatBot !== null ? (
          <BotChatGreeting entry={chatBot} left={contentSidesLeft} right={contentSidesRight} />
        ) : (
          <ThreadPlaceholder
            title={m(msg("No conversation yet"))}
            detail={m(
              msg(
                "Ask the agent to inspect the repo, run a command, or continue the active thread.",
              ),
            )}
            left={contentSidesLeft}
            right={contentSidesRight}
          />
        )}
      </BotChatContext.Provider>
    </TimelineContext.Provider>
  );
});

/** Mounted only when the thread has no messages to show, so reading top safe area never runs during timeline scroll. */
function ThreadPlaceholder(props: {
  readonly title: string;
  readonly detail: string;
  readonly left: number;
  readonly right: number;
}) {
  const theme = useTheme();
  const vertical = useSafeArea("top");
  const bottomInset = useBottomInset();
  return (
    <View
      layout={{
        position: "absolute",
        top: vertical.top,
        left: props.left + 24,
        right: props.right + 24,
        bottom: bottomInset + 84,
        justifyContent: "center",
        alignItems: "center",
        gap: 6,
      }}
    >
      <Text
        fontSize={18}
        fontWeight="bold"
        color={theme.foreground}
        textAlign="center"
        numberOfLines={0}
      >
        {props.title}
      </Text>
      <Text
        fontSize={14}
        color={theme.secondary}
        textAlign="center"
        numberOfLines={0}
        layout={{ maxWidth: 320 }}
      >
        {props.detail}
      </Text>
    </View>
  );
}
