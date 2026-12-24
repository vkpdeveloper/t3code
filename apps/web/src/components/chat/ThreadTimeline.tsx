import { botReplyChoicesShown, botStarters } from "@t3tools/client-runtime/bot-chat";
import { type BotHiddenRuns, visibleBotTurnItems } from "@t3tools/client-runtime/bots";
import { scopeThreadRef, scopedThreadKey } from "@t3tools/client-runtime/environment";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import { botStep } from "@t3tools/shared/botChatActivity";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { type ComponentProps, useLayoutEffect, useState } from "react";
import { useIncrementalTimelineEntries } from "../../hooks/useIncrementalTimelineEntries";
import type { TimelineEntriesInput, TimelineEntry } from "../../session-logic";
import {
  useQuietThreadShell,
  useThreadNodes,
  useTimelineVisibleTurnItems,
} from "../../state/entities";
import {
  peekRememberedThreadTimeline,
  rememberReadyThreadTimeline,
  resolveThreadSwitchTimeline,
  timelineHasEphemeralPreviewUrls,
} from "../ChatView.logic";
import { useBotSessionStarts, useBotSessionStatesOf, useCanRetryBotRun } from "../../state/bots";
import { useUiStateStore } from "../../uiStateStore";
import { resolveThreadLastVisitedAt } from "../Sidebar.logic";
import { useBotOkCards } from "../bots/BotOkCard";
import { FileLinkOpenerContext } from "../files/fileLinkOpener";
import { openFileLinkFromChat } from "../files/FilePreviewDialog";
import { MessagesTimeline } from "./MessagesTimeline";
import type { BotChatContext } from "./botChatContext";

type VisibleTurnItems = ReturnType<typeof useTimelineVisibleTurnItems>;

/** The previous array while the items shown are the same, as a hidden run's steps leave them. */
function createVisibleTurnItemsProjector() {
  let previous: VisibleTurnItems = [];
  return (items: VisibleTurnItems, hidden: BotHiddenRuns | null): VisibleTurnItems => {
    const next = visibleBotTurnItems(items, hidden);
    if (
      next !== items &&
      next.length === previous.length &&
      next.every((item, index) => item === previous[index])
    ) {
      return previous;
    }
    previous = next;
    return next;
  };
}

/** The previous array while the runs the user stopped are the same. */
function createStopsProjector() {
  let previous: VisibleTurnItems = [];
  return (items: VisibleTurnItems): VisibleTurnItems => {
    const next = items.filter(({ item }) => item.type === "run_interrupt_request");
    if (
      next.length !== previous.length ||
      next.some((item, index) => item.item !== previous[index]!.item)
    ) {
      previous = next;
    }
    return previous;
  };
}

interface OpenedChat {
  readonly key: string;
  readonly lastVisitedAt: string | null;
  readonly at: string;
}

/**
 * A bot's chat as it was opened: the visit before, and when. The visit this opening records would
 * hide what was new, so it is read once, until another thread shows.
 */
function useOpenedChat(threadRef: ScopedThreadRef | null, visitedAt: string | null | undefined) {
  const key = threadRef === null ? null : scopedThreadKey(threadRef);
  const [opened, setOpened] = useState<OpenedChat | null>(null);
  if (key === null) {
    if (opened !== null) setOpened(null);
    return null;
  }
  if (opened?.key !== key && visitedAt !== undefined) {
    // The clock is read in the updater: the compiler caches a bare read in render.
    setOpened(() => ({ key, lastVisitedAt: visitedAt, at: new Date().toISOString() }));
  }
  return opened?.key === key ? opened : null;
}

interface BotChatInput extends Pick<BotChatContext, "onSendReply"> {
  readonly environmentId: EnvironmentId;
  readonly bot: Bot;
}

/** What a bot's chat shows beside its messages; null outside a bot's chat. */
function useBotChatOptions(
  botChat: BotChatInput | undefined,
  input: {
    readonly turnItems: VisibleTurnItems;
    readonly activeRunId: Parameters<typeof botStep>[1];
    readonly hasOlder: boolean;
    readonly canOperate: boolean;
  },
) {
  const bot = botChat?.bot ?? null;
  const environmentId = botChat?.environmentId ?? null;
  const threadRef =
    bot === null || environmentId === null ? null : scopeThreadRef(environmentId, bot.threadId);
  const shell = useQuietThreadShell(threadRef);
  const okCards = useBotOkCards(threadRef);
  const sessions = useBotSessionStarts(environmentId, bot?.id ?? null);
  const sessionStates = useBotSessionStatesOf(environmentId, bot?.id ?? null);
  const canRetryRuns = useCanRetryBotRun(environmentId);
  const localVisit = useUiStateStore((state) =>
    threadRef === null ? undefined : state.threadLastVisitedAtById[scopedThreadKey(threadRef)],
  );
  const opened = useOpenedChat(
    threadRef,
    shell === null
      ? undefined
      : (resolveThreadLastVisitedAt(shell.lastVisitedAt, localVisit) ?? null),
  );
  const [projectStops] = useState(createStopsProjector);
  const stops = projectStops(threadRef === null ? NO_TURN_ITEMS : input.turnItems);
  if (botChat === undefined || bot === null || environmentId === null) return null;
  return {
    environmentId,
    botId: bot.id,
    botName: bot.name,
    petId: bot.pet,
    onSendReply: botChat.onSendReply,
    step: botStep(input.turnItems, input.activeRunId),
    okCards,
    sessions,
    extras: {
      recentRuns: bot.recentRuns,
      sessions: sessionStates,
      turnItems: stops,
      opened:
        opened === null || opened.lastVisitedAt === null
          ? null
          : { lastVisitedAt: opened.lastVisitedAt, at: opened.at },
      canRetryRuns,
      chatStartedAt: shell?.createdAt ?? null,
      hasOlder: input.hasOlder,
    },
    choices: botReplyChoicesShown({
      bot,
      latestRun: shell?.latestRun ?? null,
      canSend: input.canOperate && botChat.onSendReply !== undefined,
    }),
    starters: input.canOperate ? botStarters(bot) : [],
  };
}

const NO_TURN_ITEMS: VisibleTurnItems = [];

/**
 * The timeline with the streamed text. ChatView reads the thread through its quiet
 * atoms, which hold through text deltas; this reads the live turn items, so a
 * reasoning delta re-renders the timeline without re-rendering ChatView. Streamed
 * assistant text reaches only its own row, through useAssistantMessageText.
 */
export function ThreadTimeline({
  threadDetailRef,
  entriesInput,
  draftEntries,
  activeThreadKey,
  syncing,
  detailLoading,
  botHiddenRuns,
  botChat,
  ...timelineProps
}: Omit<ComponentProps<typeof MessagesTimeline>, "timelineEntries" | "botChat"> & {
  /** Null until the thread's detail may load; see resolveThreadDetailRef. */
  threadDetailRef: ScopedThreadRef | null;
  /** Without the nodes: every tool call replaces them, so the timeline reads them itself. */
  entriesInput: Omit<TimelineEntriesInput, "visibleTurnItems" | "nodes">;
  /** A local draft's optimistic rows; null for a server thread. */
  draftEntries: ReadonlyArray<TimelineEntry> | null;
  activeThreadKey: string | null;
  syncing: boolean;
  detailLoading: boolean;
  /** Set in a bot's thread: the prompts that woke it and the runs it kept quiet stay out of view. */
  botHiddenRuns?: BotHiddenRuns;
  /** Set in a bot's thread showing its chat; what it does and its cards are read here. */
  botChat?: BotChatInput | undefined;
}) {
  const allTurnItems = useTimelineVisibleTurnItems(threadDetailRef);
  const nodes = useThreadNodes(threadDetailRef);
  const botChatOptions = useBotChatOptions(botChat, {
    turnItems: allTurnItems,
    activeRunId: timelineProps.runningRunId ?? null,
    hasOlder: timelineProps.historyControls?.hasMoreHistory === true,
    canOperate: timelineProps.canOperateThread === true,
  });
  const [projectVisibleTurnItems] = useState(createVisibleTurnItemsProjector);
  const visibleTurnItems = projectVisibleTurnItems(allTurnItems, botHiddenRuns ?? null);
  const remembered = peekRememberedThreadTimeline<ReadonlyArray<TimelineEntry>>(activeThreadKey);
  const serverEntries = useIncrementalTimelineEntries(
    activeThreadKey,
    {
      ...entriesInput,
      nodes,
      visibleTurnItems,
    },
    remembered,
  );
  const entries = draftEntries ?? serverEntries;
  const displayedEntries = resolveThreadSwitchTimeline({
    loading: entries.length === 0 && syncing,
    activeThreadKey,
    nextEntries: entries,
    rememberedForActive: remembered,
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- stores the committed ready timeline in the module-level cache used during thread switches
  useLayoutEffect(() => {
    if (detailLoading || entries.length === 0 || timelineHasEphemeralPreviewUrls(entries)) {
      return;
    }
    rememberReadyThreadTimeline({ threadKey: activeThreadKey, entries });
  }, [activeThreadKey, detailLoading, entries]);
  return (
    <FileLinkOpenerContext value={openFileLinkFromChat}>
      <MessagesTimeline
        {...timelineProps}
        syncing={syncing}
        timelineEntries={displayedEntries}
        {...(botChatOptions === null ? {} : { botChat: botChatOptions })}
      />
    </FileLinkOpenerContext>
  );
}
