import { type BotStep, sameBotStep } from "@t3tools/shared/botChatActivity";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import { useLocale, useMessages } from "gt-react";
import { useState } from "react";
import type { MessageResolver } from "../../i18n/messages";
import {
  computeStableMessagesTimelineRows,
  handoffRunsSignature,
  type MessagesTimelineRowsInput,
  sameRowsInput,
  deriveMessagesTimelineRowsWithState,
  type StableMessagesTimelineRowsState,
  type MessagesTimelineRow,
} from "./MessagesTimeline.logic";
import { type HandoffTimelineRun } from "./V2LifecycleRow";
import type { BotSessionStart } from "../../state/bots";
import { type BotChatExtrasSource, cachedBotChatRow, deriveBotChatRows } from "./botChatRows";
import type { TimelineEntry } from "../../session-logic";

const EMPTY_TIMELINE_RUNS: ReadonlyArray<HandoffTimelineRun> = [];

function createHandoffRunsProjector() {
  let source: ReadonlyArray<HandoffTimelineRun> | null = null;
  let signature = "";
  let value: ReadonlyArray<HandoffTimelineRun> = EMPTY_TIMELINE_RUNS;
  return (runs: ReadonlyArray<HandoffTimelineRun>): ReadonlyArray<HandoffTimelineRun> => {
    if (source === runs) return value;
    const nextSignature = handoffRunsSignature(runs);
    if (nextSignature !== signature) {
      signature = nextSignature;
      value = runs.map((run) => ({
        id: run.id,
        ordinal: run.ordinal,
        providerInstanceId: run.providerInstanceId,
        modelSelection: run.modelSelection,
      }));
    }
    source = runs;
    return value;
  };
}

export function useStableHandoffRuns(
  runs: ReadonlyArray<HandoffTimelineRun>,
): ReadonlyArray<HandoffTimelineRun> {
  const [project] = useState(createHandoffRunsProjector);
  return project(runs);
}

interface TimelineRowsEntry {
  readonly identity: string;
  readonly locale: string;
  readonly projection: ReturnType<typeof deriveMessagesTimelineRowsWithState>;
}

function createRowsProjector() {
  let current: TimelineRowsEntry | undefined;
  // Retain derived rows only while their exact timelineEntries array stays alive.
  const cachedByEntries = new WeakMap<
    MessagesTimelineRowsInput["timelineEntries"],
    TimelineRowsEntry
  >();
  return (
    identity: string,
    locale: string,
    input: MessagesTimelineRowsInput,
    resolve: MessageResolver,
  ) => {
    if (current?.identity !== identity) {
      if (current && current.projection.input.timelineEntries.length > 0) {
        cachedByEntries.set(current.projection.input.timelineEntries, current);
      }
      current = cachedByEntries.get(input.timelineEntries);
    }
    const previous =
      current?.identity === identity && current.locale === locale ? current.projection : null;
    if (previous && sameRowsInput(previous.input, input)) return previous.rows;
    const projection = deriveMessagesTimelineRowsWithState(input, previous, resolve);
    current = { identity, locale, projection };
    return projection.rows;
  };
}

type BotChatRowsInput = Parameters<typeof deriveBotChatRows>[0];

/**
 * A bot chat's rows, derived again only when the entries it shows, its working state or step
 * change. Its run's work steps change the entries but none of the rows, so they cost no rows.
 */
function createBotChatRowsProjector() {
  let previous: {
    input: BotChatRowsInput;
    shown: ReadonlyArray<TimelineEntry>;
    rows: MessagesTimelineRow[];
  } | null = null;
  return (input: BotChatRowsInput) => {
    const sameOptions =
      previous !== null &&
      previous.input.isWorking === input.isWorking &&
      previous.input.latestRun?.runId === input.latestRun?.runId &&
      previous.input.latestRun?.status === input.latestRun?.status &&
      previous.input.environmentId === input.environmentId &&
      previous.input.okCards === input.okCards &&
      previous.input.sessions === input.sessions &&
      previous.input.extras === input.extras &&
      previous.input.choices === input.choices &&
      sameBotStep(previous.input.step, input.step);
    if (sameOptions && previous!.input.timelineEntries === input.timelineEntries) {
      return previous!.rows;
    }
    const shown = input.timelineEntries.filter((entry) => cachedBotChatRow(entry) !== null);
    if (
      sameOptions &&
      shown.length === previous!.shown.length &&
      shown.every((entry, index) => entry === previous!.shown[index])
    ) {
      previous = { ...previous!, input };
      return previous.rows;
    }
    previous = { input, shown, rows: deriveBotChatRows(input) };
    return previous.rows;
  };
}

/**
 * Rows derived from the previous projection of the same list, so a streamed
 * text update patches its message rows instead of deriving every row again.
 * `botChat` derives a bot's chat instead, which leaves the work out.
 */
export function useIncrementalTimelineRows(
  identity: string,
  input: MessagesTimelineRowsInput,
  botChat?: {
    readonly environmentId: EnvironmentId;
    readonly step: BotStep | null;
    readonly okCards: ReadonlyArray<BotOkCard>;
    readonly sessions: ReadonlyArray<BotSessionStart>;
    readonly extras: BotChatExtrasSource | undefined;
    readonly choices: ReadonlyArray<string> | undefined;
  },
): MessagesTimelineRow[] {
  // Keyed on the locale: without a GTProvider, useMessages() returns a new function every render.
  const locale = useLocale();
  const resolve = useMessages();
  const [project] = useState(createRowsProjector);
  const [projectBotChat] = useState(createBotChatRowsProjector);
  if (botChat !== undefined) {
    return projectBotChat({
      timelineEntries: input.timelineEntries,
      isWorking: input.isWorking,
      latestRun: input.latestRun ?? null,
      step: botChat.step,
      okCards: botChat.okCards,
      sessions: botChat.sessions,
      extras: botChat.extras,
      choices: botChat.choices,
      environmentId: botChat.environmentId,
    });
  }
  return project(identity, locale, { ...input, locale }, resolve);
}

function createStableRowsProjector() {
  let currentIdentity = "";
  let currentSource: MessagesTimelineRow[] | null = null;
  let currentStable: StableMessagesTimelineRowsState = { byId: new Map(), result: [] };
  const cachedBySource = new WeakMap<
    MessagesTimelineRow[],
    { readonly identity: string; readonly stable: StableMessagesTimelineRowsState }
  >();
  return (rows: MessagesTimelineRow[], identity: string): MessagesTimelineRow[] => {
    if (currentIdentity === identity && currentSource === rows) {
      return currentStable.result;
    }
    if (currentIdentity !== identity) {
      if (currentSource && currentSource.length > 0) {
        cachedBySource.set(currentSource, { identity: currentIdentity, stable: currentStable });
      }
      const restored = cachedBySource.get(rows);
      if (restored && restored.identity === identity) {
        currentIdentity = identity;
        currentSource = rows;
        currentStable = restored.stable;
        return currentStable.result;
      }
    }
    const stable = computeStableMessagesTimelineRows(
      rows,
      currentIdentity === identity ? currentStable : { byId: new Map(), result: [] },
    );
    currentIdentity = identity;
    currentSource = rows;
    currentStable = stable;
    return stable.result;
  };
}

export function useStableRows(
  rows: MessagesTimelineRow[],
  identity: string,
): MessagesTimelineRow[] {
  const [project] = useState(createStableRowsProjector);
  return project(rows, identity);
}
