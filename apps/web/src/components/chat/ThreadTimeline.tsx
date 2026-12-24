import { type BotHiddenRuns, visibleBotTurnItems } from "@t3tools/client-runtime/bots";
import { botChatActivity } from "@t3tools/shared/botChatActivity";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { type ComponentProps, useLayoutEffect, useState } from "react";
import { useIncrementalTimelineEntries } from "../../hooks/useIncrementalTimelineEntries";
import type { TimelineEntriesInput, TimelineEntry } from "../../session-logic";
import { useThreadNodes, useTimelineVisibleTurnItems } from "../../state/entities";
import {
  peekRememberedThreadTimeline,
  rememberReadyThreadTimeline,
  resolveThreadSwitchTimeline,
  timelineHasEphemeralPreviewUrls,
} from "../ChatView.logic";
import { useBotSessionStarts } from "../../state/bots";
import { useBotOkCards } from "../bots/BotOkCard";
import { FileLinkOpenerContext } from "../files/fileLinkOpener";
import { openFileLinkFromChat } from "../files/FilePreviewDialog";
import { MessagesTimeline } from "./MessagesTimeline";
import type { BotChatTimelineOptions } from "./BotChatTimelineRows";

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
  /** Set in a bot's thread showing its chat; the live activity and its cards are read here. */
  botChat?: Omit<BotChatTimelineOptions, "activity" | "okCards" | "sessions"> | undefined;
}) {
  const allTurnItems = useTimelineVisibleTurnItems(threadDetailRef);
  const nodes = useThreadNodes(threadDetailRef);
  const activity =
    botChat === undefined
      ? null
      : botChatActivity(allTurnItems, timelineProps.runningRunId ?? null);
  const okCards = useBotOkCards(botChat === undefined ? null : threadDetailRef);
  const sessions = useBotSessionStarts(botChat?.environmentId ?? null, botChat?.botId ?? null);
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
        {...(botChat === undefined ? {} : { botChat: { ...botChat, activity, okCards, sessions } })}
      />
    </FileLinkOpenerContext>
  );
}
