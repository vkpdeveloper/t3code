import { useAtomValue } from "@effect/atom-react";
import { type BotRoutine, botRoutines } from "@t3tools/client-runtime/bot-routines";
import { withBotStep } from "@t3tools/client-runtime/bot-status";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import { type BotSessionState, bySessionStatus } from "@t3tools/client-runtime/state/bot-status";
import { type BotStep, botStep } from "@t3tools/shared/botChatActivity";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type {
  Bot,
  BotActivityEntry,
  BotArtifactEntry,
  BotMemoryNote,
  BotSkill,
} from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import type { ScheduledTask } from "@t3tools/contracts/scheduledTask";
import { part, plural, T, useGT, useLocale, useMessages } from "gt-react";
import {
  Box,
  BrainIcon,
  ChevronRightIcon,
  CornerDownRightIcon,
  DownloadIcon,
  EllipsisIcon,
  EyeIcon,
  EyeOffIcon,
  FileIcon,
  FolderIcon,
  HistoryIcon,
  KeyRoundIcon,
  PanelRightIcon,
  PauseIcon,
  PencilIcon,
  PlayIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from "~/lib/icons";
import { Link } from "@tanstack/react-router";
import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from "react";

import { useAssetUrlRefresh, useAssetUrlState } from "../../assets/assetUrls";
import { useComposerHandleContext } from "../../composerHandleContext";
import { requestConfirmDialog } from "../../confirmDialog";
import { useClientSettings } from "../../hooks/useSettings";
import { cn } from "../../lib/utils";
import { type BotPanelSection, useRightPanelStore } from "../../rightPanelStore";
import type { EnvironmentBot } from "../../state/botEntries";
import {
  openBotDialog,
  useBotForThread,
  useBotSessionStates,
  useBotStatus,
  useEnvironmentBots,
} from "../../state/bots";
import {
  useQuietThreadProjection,
  useQuietThreadShell,
  useQuietThreadVisibleTurnItems,
} from "../../state/entities";
import { useEnvironmentQuery } from "../../state/query";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { formatDayAwareTimestamp, formatShortTimestamp } from "../../timestampFormat";
import { getTriggerDisplayModelName } from "../chat/providerIconUtils";
import { ThreadDetailsSection } from "../chat/ThreadDetailsSection";
import {
  THREAD_DETAILS_PANEL_CHEVRON_CLASS,
  THREAD_DETAILS_PANEL_ICON_CLASS,
  THREAD_DETAILS_PANEL_LABEL_CLASS,
  THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS,
  THREAD_DETAILS_PANEL_META_ACTION_CLASS,
  THREAD_DETAILS_PANEL_ROW_CLASS,
} from "../chat/threadDetailsPanelStyles";
import { RelativeTimeLabel } from "../sidebar/SidebarThreadRow";
import { Button } from "../ui/button";
import { ScheduledTaskEditorDialog } from "../settings/ScheduledTasksSettings";
import { scheduleLabel } from "../settings/scheduledTasksSettings.logic";
import { SettingsScopeProvider } from "../settings/SettingsScopeContext";
import { DraftInput } from "../ui/draft-input";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { Skeleton } from "../ui/skeleton";
import { Switch } from "../ui/switch";
import { Textarea } from "../ui/textarea";
import { toastBotFailure, toastBotUndo } from "./botFailureToast";
import { BotOkAnswerButtons, useBotOkCards, useRevealInBotChat } from "./BotOkCard";
import { BotSessionStatusIcon, useBotSessionPhrase } from "./BotSessionPill";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotStatusLabel } from "./botStatusCopy";
import { BotSecretsSection } from "./BotSecretsSection";
import { useBotPet } from "./petRegistry";
import { useStopTurn } from "./useStopTurn";

const IMAGE_FILE = /\.(png|jpe?g|gif|webp|avif|svg)$/i;

// A static row that does not open anything, two lines tall when it has a detail.
const STATIC_ROW_CLASS = cn(THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS, "flex items-center");
const LINK_ROW_CLASS = cn(THREAD_DETAILS_PANEL_ROW_CLASS, "flex h-auto min-h-8 items-center py-1");
// Lists that grow scroll inside the card; ThreadDetailsCard leaves them out of its fit.
const LIST_CLASS = "max-h-72 overflow-y-auto px-2.5 pt-1 pb-2";

/** In place of a list that has not loaded: loading rows, or why it could not with Try again. */
function BotListWaiting({
  query,
}: {
  readonly query: { readonly error: string | null; readonly refresh: () => void };
}) {
  const gt = useGT();
  if (query.error !== null) {
    return (
      <div role="alert" className="flex items-center gap-2 text-xs">
        <p className="min-w-0 flex-1 text-destructive">{query.error}</p>
        <Button size="xs" variant="outline" onClick={query.refresh}>
          <T>Try again</T>
        </Button>
      </div>
    );
  }
  return (
    <div role="status" aria-label={gt`Loading`} className="space-y-2 py-1">
      <Skeleton className="h-3.5 w-3/4" />
      <Skeleton className="h-3.5 w-1/2" />
      <Skeleton className="h-3.5 w-2/3" />
    </div>
  );
}

/** What the bot is doing right now, and the subagents it has out. Hidden while it rests. */
export function BotNowSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const shell = useQuietThreadShell(ref);
  const items = useQuietThreadVisibleTurnItems(ref);
  const projection = useQuietThreadProjection(ref)?.projection;
  const activeRunId = shell?.runtime?.activeRunId ?? null;
  const step = botStep(items, activeRunId);
  const subagents = (projection?.subagents ?? []).filter((subagent) =>
    ACTIVE_SUBAGENT_STATUSES.has(subagent.status),
  );
  if (activeRunId === null && !entry.bot.paused && subagents.length === 0) return null;
  return (
    <ThreadDetailsSection headingId="thread-details-bot-now-heading" title={gt`Now`}>
      <ul className="m-0 list-none p-0">
        {entry.bot.paused ? (
          <li className={STATIC_ROW_CLASS}>
            <PauseIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />
            <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
              {gt({ context: "a bot's status" })`Paused`}
            </span>
          </li>
        ) : null}
        {activeRunId === null ? null : <BotActivityNowRow entry={entry} step={step} />}
        {subagents.map((subagent) => (
          <li key={subagent.id}>
            <BotThreadRow
              open={
                subagent.childThreadId === null
                  ? null
                  : scopeThreadRef(entry.environmentId, subagent.childThreadId)
              }
              icon={<CornerDownRightIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
              title={subagent.title ?? gt({ context: "a child agent with no title" })`Helper`}
              detail={null}
            />
          </li>
        ))}
      </ul>
    </ThreadDetailsSection>
  );
}

function BotActivityNowRow({
  entry,
  step,
}: {
  readonly entry: EnvironmentBot;
  readonly step: BotStep | null;
}) {
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const label = useBotStatusLabel(entry, withBotStep(useBotStatus(entry), step));
  return (
    <li className={STATIC_ROW_CLASS}>
      <BotPetAvatar pet={pet} state="thinking" size={16} hold className="shrink-0" />
      <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
        {label}
      </span>
    </li>
  );
}

/** Its cards waiting for an OK and the sessions waiting on the user. Hidden when nothing waits. */
export function BotNeedsYouSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const pendingCards = useBotOkCards(ref).filter((card) => card.answeredAt === null);
  const reveal = useRevealInBotChat(ref);
  const waiting = useBotSessionStates(entry).filter((state) => state.status === "needs-input");
  const pendingOks = entry.bot.pendingOks ?? pendingCards.length;
  if (pendingOks === 0 && waiting.length === 0) return null;
  return (
    <ThreadDetailsSection headingId="thread-details-bot-needs-you-heading" title={gt`Needs you`}>
      <ul className="m-0 list-none p-0">
        {pendingOks > 0 && pendingCards.length === 0 ? (
          <li className={STATIC_ROW_CLASS}>
            <TriangleAlertIcon
              aria-hidden
              className={cn(THREAD_DETAILS_PANEL_ICON_CLASS, "text-warning")}
            />
            <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
              {gt`${{ count: pendingOks }} waiting for your OK`}
            </span>
          </li>
        ) : null}
        {pendingCards.map((card) => (
          <li key={card.id} className="pb-1.5">
            <button
              type="button"
              className={LINK_ROW_CLASS}
              onClick={() => reveal(`bot-ok:${card.id}`)}
            >
              <TriangleAlertIcon
                aria-hidden
                className={cn(THREAD_DETAILS_PANEL_ICON_CLASS, "text-warning")}
              />
              <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
                {card.title}
              </span>
            </button>
            <div className="ps-8.5 pe-2.5">
              <BotOkAnswerButtons environmentId={entry.environmentId} card={card} size="xs" />
            </div>
          </li>
        ))}
        {waiting.map((state) => (
          <li key={state.session.threadId}>
            <BotThreadRow
              open={state.ref}
              icon={<BotSessionStatusIcon state={state} />}
              title={state.title}
              detail={null}
            />
          </li>
        ))}
      </ul>
    </ThreadDetailsSection>
  );
}

const SESSIONS_SHOWN = 3;

/** A row that opens a thread, with an optional muted second line. */
function BotThreadRow(props: {
  readonly open: ScopedThreadRef | null;
  readonly icon: ReactNode;
  readonly title: string;
  readonly detail: string | null;
}) {
  const body = (
    <>
      {props.icon}
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate">{props.title}</span>
        {props.detail ? (
          <span className="truncate text-2xs font-normal text-muted-foreground">
            {props.detail}
          </span>
        ) : null}
      </span>
    </>
  );
  return props.open === null ? (
    <div className={cn(STATIC_ROW_CLASS, "h-auto min-h-8 py-1 sm:h-auto")}>{body}</div>
  ) : (
    <Link
      to="/$environmentId/$threadId"
      params={buildThreadRouteParams(props.open)}
      className={LINK_ROW_CLASS}
    >
      {body}
    </Link>
  );
}

function BotSessionSummaryRow({ state }: { readonly state: BotSessionState }) {
  const status = useBotSessionPhrase(state);
  const detail = [status, state.session.goal, state.session.machine]
    .filter((text): text is string => typeof text === "string" && text.length > 0)
    .join(" · ");
  return (
    <li>
      <BotThreadRow
        open={state.ref}
        icon={<BotSessionStatusIcon state={state} />}
        title={state.title}
        detail={detail === "" ? null : detail}
      />
    </li>
  );
}

/**
 * The newest sessions it started or watches. Show all opens the full list, with its controls, in
 * a right panel tab, or in place when `allInCard`.
 */
export function BotSessionsCardSection({
  entry,
  allInCard,
}: {
  readonly entry: EnvironmentBot;
  readonly allInCard: boolean;
}) {
  const gt = useGT();
  const states = useBotSessionStates(entry);
  const [expanded, setExpanded] = useState(false);
  const showAll = allInCard && expanded;
  const hasMore = states.length > 0 || entry.bot.watchAll !== "off";
  return (
    <ThreadDetailsSection
      headingId="thread-details-bot-sessions-heading"
      title={gt`Sessions`}
      actions={
        hasMore ? (
          <button
            type="button"
            className={THREAD_DETAILS_PANEL_META_ACTION_CLASS}
            aria-expanded={allInCard ? showAll : undefined}
            onClick={() =>
              allInCard
                ? setExpanded(!expanded)
                : useRightPanelStore
                    .getState()
                    .openBotSection(
                      { environmentId: entry.environmentId, threadId: entry.bot.threadId },
                      "sessions",
                    )
            }
          >
            {showAll ? gt`Show less` : gt`Show all`}
          </button>
        ) : null
      }
    >
      {showAll ? (
        <div data-thread-details-bot-list className={LIST_CLASS}>
          <BotSessionsSection entry={entry} />
        </div>
      ) : states.length === 0 ? (
        <div className="px-2.5 py-1">
          <NoSessions />
        </div>
      ) : (
        <ul className="m-0 list-none p-0">
          {states
            .toSorted(bySessionStatus)
            .slice(0, SESSIONS_SHOWN)
            .map((state) => (
              <BotSessionSummaryRow key={state.session.threadId} state={state} />
            ))}
        </ul>
      )}
    </ThreadDetailsSection>
  );
}

/** Its morning brief and its routines, each with its switch. */
export function BotRoutinesCardSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  return (
    <ThreadDetailsSection headingId="thread-details-bot-routines-heading" title={gt`Routines`}>
      <div data-thread-details-bot-list className={cn(LIST_CLASS, "pt-0.5")}>
        <BotRoutinesSection entry={entry} />
      </div>
    </ThreadDetailsSection>
  );
}

/**
 * One row for a part of the bot. In the card it opens the part in place, loading its data only
 * while open; otherwise it opens the part as a right panel tab.
 */
function BotDisclosure(props: {
  readonly icon: ReactNode;
  readonly title: string;
  readonly detail?: string | null;
  /** Set when the part lives in the right panel rather than the card. */
  readonly panel: { readonly entry: EnvironmentBot; readonly section: BotPanelSection } | null;
  readonly children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const { panel } = props;
  return (
    <div>
      <button
        type="button"
        className={cn(THREAD_DETAILS_PANEL_ROW_CLASS, "flex items-center")}
        aria-expanded={panel === null ? open : undefined}
        onClick={() =>
          panel === null
            ? setOpen(!open)
            : useRightPanelStore
                .getState()
                .openBotSection(
                  { environmentId: panel.entry.environmentId, threadId: panel.entry.bot.threadId },
                  panel.section,
                )
        }
      >
        {props.icon}
        <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
          {props.title}
        </span>
        {props.detail ? (
          <span className="shrink-0 text-xs font-normal text-muted-foreground tabular-nums">
            {props.detail}
          </span>
        ) : null}
        {panel === null ? (
          <ChevronRightIcon
            aria-hidden
            className={cn(THREAD_DETAILS_PANEL_CHEVRON_CLASS, open && "rotate-90")}
          />
        ) : (
          <PanelRightIcon aria-hidden className={THREAD_DETAILS_PANEL_CHEVRON_CLASS} />
        )}
      </button>
      {panel === null && open ? (
        <div data-thread-details-bot-list className={LIST_CLASS}>
          {props.children}
        </div>
      ) : null}
    </div>
  );
}

interface BotPartRowProps {
  readonly entry: EnvironmentBot;
  /** Opens in place in the card; otherwise as a right panel tab. */
  readonly inCard: boolean;
}

export function BotActivityDisclosure({ entry, inCard }: BotPartRowProps) {
  const gt = useGT();
  const { runsToday, dailyRunCap } = entry.bot;
  return (
    <BotDisclosure
      icon={<HistoryIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt`Activity`}
      detail={
        !runsToday
          ? null
          : dailyRunCap === null
            ? gt`${{ count: runsToday }} today`
            : gt`${{ count: runsToday }} of ${{ limit: dailyRunCap }} today`
      }
      panel={inCard ? null : { entry, section: "activity" }}
    >
      <BotActivitySection entry={entry} />
    </BotDisclosure>
  );
}

export function BotFilesDisclosure({ entry, inCard }: BotPartRowProps) {
  const gt = useGT();
  return (
    <BotDisclosure
      icon={<FolderIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt({ context: "files a bot made" })`Files`}
      panel={inCard ? null : { entry, section: "files" }}
    >
      <BotArtifactsSection entry={entry} />
    </BotDisclosure>
  );
}

export function BotMemoryDisclosure({ entry, inCard }: BotPartRowProps) {
  const gt = useGT();
  return (
    <BotDisclosure
      icon={<BrainIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt`Memory`}
      panel={inCard ? null : { entry, section: "memory" }}
    >
      <BotMemorySection entry={entry} />
    </BotDisclosure>
  );
}

export function BotSkillsDisclosure({ entry, inCard }: BotPartRowProps) {
  const gt = useGT();
  return (
    <BotDisclosure
      icon={<Box aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt`Skills`}
      panel={inCard ? null : { entry, section: "skills" }}
    >
      <BotSkillsSection entry={entry} />
    </BotDisclosure>
  );
}

export function BotSecretsDisclosure({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  return (
    <BotDisclosure
      icon={<KeyRoundIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt`Secrets`}
      panel={null}
    >
      <BotSecretsSection entry={entry} />
    </BotDisclosure>
  );
}

/** A part of the bot as a right panel tab, with room for a long list. Nothing outside a bot's thread. */
export function BotPanelView({
  threadRef,
  section,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly section: BotPanelSection;
}) {
  const entry = useBotForThread(threadRef);
  if (entry === null) return null;
  return (
    <div className="h-full min-h-0 overflow-y-auto px-4 py-3">
      {section === "activity" ? (
        <BotActivitySection entry={entry} roomy />
      ) : section === "files" ? (
        <BotArtifactsSection entry={entry} />
      ) : section === "memory" ? (
        <BotMemorySection entry={entry} />
      ) : section === "skills" ? (
        <BotSkillsSection entry={entry} />
      ) : (
        <BotSessionsSection entry={entry} />
      )}
    </div>
  );
}

function BotMemorySection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const input = { environmentId: entry.environmentId, input: { botId: entry.bot.id } };
  const memory = useEnvironmentQuery(serverEnvironment.botMemory(input));
  const addNote = useAtomCommand(serverEnvironment.addBotMemory);
  const canOperate = useAtomValue(
    serverEnvironment.addBotMemory.permissionAtom(entry.environmentId),
  );
  const [draft, setDraft] = useState("");
  const add = async () => {
    const text = draft.trim();
    if (text === "") return;
    const result = await addNote({ ...input, input: { botId: entry.bot.id, text } });
    if (result._tag === "Success") {
      setDraft("");
      memory.refresh();
    } else {
      toastBotFailure(gt`Could not add the note`, result, m);
    }
  };
  return (
    <div className="space-y-2">
      {memory.data === null ? <BotListWaiting query={memory} /> : null}
      {memory.data?.notes.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          <T>No notes yet.</T>
        </p>
      ) : null}
      <ul className="space-y-1">
        {memory.data?.notes.map((note) => (
          <MemoryNoteRow
            key={note.id}
            entry={entry}
            note={note}
            canOperate={canOperate}
            onChanged={memory.refresh}
          />
        ))}
      </ul>
      {canOperate ? (
        <form
          className="flex gap-1.5"
          onSubmit={(event) => {
            event.preventDefault();
            void add();
          }}
        >
          <Textarea
            size="sm"
            rows={1}
            value={draft}
            aria-label={gt`New note`}
            placeholder={gt`Add a note`}
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={submitOnEnter}
          />
          <Button size="sm" type="submit" disabled={draft.trim() === ""}>
            <T>Add</T>
          </Button>
        </form>
      ) : null}
    </div>
  );
}

/** Enter saves a note; Shift+Enter starts a new line in it. */
function submitOnEnter(event: KeyboardEvent<HTMLTextAreaElement>) {
  if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
  event.preventDefault();
  event.currentTarget.form?.requestSubmit();
}

function MemoryNoteRow({
  entry,
  note,
  canOperate,
  onChanged,
}: {
  readonly entry: EnvironmentBot;
  readonly note: BotMemoryNote;
  readonly canOperate: boolean;
  readonly onChanged: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const [editing, setEditing] = useState<string | null>(null);
  const updateNote = useAtomCommand(serverEnvironment.updateBotMemory);
  const deleteNote = useAtomCommand(serverEnvironment.deleteBotMemory);
  const addNote = useAtomCommand(serverEnvironment.addBotMemory);
  const target = { environmentId: entry.environmentId };
  if (editing !== null) {
    return (
      <li>
        <form
          className="flex gap-1.5"
          onSubmit={async (event) => {
            event.preventDefault();
            const result = await updateNote({
              ...target,
              input: { botId: entry.bot.id, noteId: note.id, text: editing.trim() },
            });
            if (result._tag === "Success") {
              setEditing(null);
              onChanged();
            } else {
              toastBotFailure(gt`Could not save the note`, result, m);
            }
          }}
        >
          <Textarea
            size="sm"
            rows={1}
            autoFocus
            value={editing}
            aria-label={gt`Note`}
            onChange={(event) => setEditing(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                // Leaves the note as it was; the panel around it stays open.
                event.stopPropagation();
                setEditing(null);
                return;
              }
              submitOnEnter(event);
            }}
          />
          <Button size="sm" type="submit" disabled={editing.trim() === ""}>
            <T>Save</T>
          </Button>
        </form>
      </li>
    );
  }
  return (
    <li className="group flex items-start gap-1 text-xs">
      <button
        type="button"
        disabled={!canOperate}
        onClick={() => setEditing(note.text)}
        className="min-w-0 flex-1 cursor-text rounded px-1 py-0.5 text-left hover:bg-accent disabled:cursor-default"
      >
        {note.text}
      </button>
      {canOperate ? (
        <Button
          size="icon-xs"
          variant="ghost-destructive"
          aria-label={gt`Delete note`}
          onClick={async () => {
            const result = await deleteNote({
              ...target,
              input: { botId: entry.bot.id, noteId: note.id },
            });
            if (result._tag === "Failure") {
              toastBotFailure(gt`Could not delete the note`, result, m);
              return;
            }
            onChanged();
            toastBotUndo(
              gt`Note deleted`,
              gt({ context: "brings back what was deleted" })`Undo`,
              async () => {
                const restored = await addNote({
                  ...target,
                  input: { botId: entry.bot.id, text: note.text },
                });
                if (restored._tag === "Success") onChanged();
                else toastBotFailure(gt`Could not bring the note back`, restored, m);
              },
            );
          }}
        >
          <Trash2Icon />
        </Button>
      ) : null}
    </li>
  );
}

function BotArtifactsSection({ entry }: { readonly entry: EnvironmentBot }) {
  const artifacts = useEnvironmentQuery(
    serverEnvironment.botArtifacts({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    }),
  );
  if (artifacts.data === null) return <BotListWaiting query={artifacts} />;
  if (artifacts.data.entries.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        <T>Nothing here yet. Files the bot makes show up here.</T>
      </p>
    );
  }
  return (
    <ul className="space-y-0.5">
      {artifacts.data.entries.map((artifact) => (
        <ArtifactRow key={artifact.path} entry={entry} artifact={artifact} />
      ))}
      {artifacts.data.truncated ? (
        <li className="text-xs text-muted-foreground">
          <T>More files are in the folder.</T>
        </li>
      ) : null}
    </ul>
  );
}

function ArtifactRow({
  entry,
  artifact,
}: {
  readonly entry: EnvironmentBot;
  readonly artifact: BotArtifactEntry;
}) {
  const gt = useGT();
  const threadRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const depth = artifact.path.split("/").length - 1;
  const name = artifact.path.split("/").at(-1) ?? artifact.path;
  const isImage = artifact.kind === "file" && IMAGE_FILE.test(name);
  const thumbnail = useAssetUrlState(
    entry.environmentId,
    isImage
      ? { _tag: "media-file", threadId: entry.bot.threadId, path: artifact.absolutePath }
      : null,
    artifact.modifiedAt,
  );
  const downloadUrl = useAssetUrlRefresh(
    entry.environmentId,
    artifact.kind === "file"
      ? {
          _tag: "media-file",
          threadId: entry.bot.threadId,
          path: artifact.absolutePath,
          disposition: "attachment",
        }
      : null,
  );
  if (artifact.kind === "directory") {
    return (
      <li
        className="flex items-center gap-1.5 text-xs text-muted-foreground"
        style={{ paddingInlineStart: depth * 12 }}
      >
        <FolderIcon className="size-3.5 shrink-0" />
        <span className="truncate">{name}</span>
      </li>
    );
  }
  return (
    <li className="flex items-center gap-1.5 text-xs" style={{ paddingInlineStart: depth * 12 }}>
      {isImage && thumbnail._tag === "Success" ? (
        <img src={thumbnail.url} alt="" className="size-6 shrink-0 rounded object-cover" />
      ) : (
        <FileIcon className="size-3.5 shrink-0 text-muted-foreground" />
      )}
      <button
        type="button"
        className="min-w-0 flex-1 cursor-pointer truncate text-left hover:underline"
        onClick={() => useRightPanelStore.getState().openFile(threadRef, artifact.absolutePath)}
      >
        {name}
      </button>
      <span className="shrink-0 text-2xs text-muted-foreground tabular-nums">
        <RelativeTimeLabel timestamp={artifact.modifiedAt} />
      </span>
      <Button
        size="icon-xs"
        variant="ghost-muted"
        aria-label={gt`Download ${{ name }}`}
        onClick={async () => {
          const url = await downloadUrl();
          if (url === null) return;
          const link = document.createElement("a");
          link.href = url;
          link.download = name;
          link.click();
        }}
      >
        <DownloadIcon />
      </Button>
    </li>
  );
}

function BotSkillsSection({ entry }: { readonly entry: EnvironmentBot }) {
  const skills = useEnvironmentQuery(
    serverEnvironment.botSkills({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    }),
  );
  const gt = useGT();
  const startMessage = useStartBotMessage();
  const { refresh } = skills;
  const activeRunId =
    useQuietThreadShell(scopeThreadRef(entry.environmentId, entry.bot.threadId))?.runtime
      ?.activeRunId ?? null;
  const listedForRun = useRef(activeRunId);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the bot builds, changes and removes skills in its own folder during a run; read the folder again when a run starts or ends
  useEffect(() => {
    if (listedForRun.current === activeRunId) return;
    listedForRun.current = activeRunId;
    refresh();
  }, [activeRunId, refresh]);
  if (skills.data === null) return <BotListWaiting query={skills} />;
  if (skills.data.skills.length === 0) {
    return (
      <div className="space-y-2">
        <p className="text-xs text-muted-foreground">
          <T>No skills yet</T>
        </p>
        <div className="flex flex-wrap gap-1.5">
          <Button
            size="xs"
            variant="outline"
            onClick={() =>
              startMessage(
                gt({
                  context: "start of a message to a bot; what it should learn follows",
                })`Learn how to `,
              )
            }
          >
            <T>Teach it something</T>
          </Button>
          <Button
            size="xs"
            variant="outline"
            render={<a href="https://skills.sh" target="_blank" rel="noreferrer noopener" />}
          >
            <T>Browse skills</T>
          </Button>
        </div>
      </div>
    );
  }
  return (
    <ul className="space-y-0.5">
      {skills.data.skills.map((skill) => (
        <BotSkillRow key={skill.name} entry={entry} skill={skill} onDeleted={skills.refresh} />
      ))}
    </ul>
  );
}

function BotSkillRow({
  entry,
  skill,
  onDeleted,
}: {
  readonly entry: EnvironmentBot;
  readonly skill: BotSkill;
  readonly onDeleted: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const remove = useAtomCommand(serverEnvironment.deleteBotSkill);
  const canDelete = useAtomValue(
    serverEnvironment.deleteBotSkill.permissionAtom(entry.environmentId),
  );
  const [deleting, setDeleting] = useState(false);
  const threadRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const confirmDelete = async () => {
    const confirmed = await requestConfirmDialog(
      [
        gt`Delete the skill "${{ name: skill.name }}"?`,
        gt`${{ name: entry.bot.name }} will not be able to do this any more. The skill's saved data stays.`,
      ].join("\n"),
      { variant: "destructive", confirmLabel: gt`Delete` },
    );
    if (confirmed !== true) return;
    setDeleting(true);
    const result = await remove({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name: skill.name },
    });
    setDeleting(false);
    if (result._tag === "Success") onDeleted();
    else toastBotFailure(gt`Could not delete the skill`, result, m);
  };
  return (
    <li className="flex items-center gap-1.5 text-xs">
      <Box aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
      <SharedTooltipTrigger
        render={
          <button
            type="button"
            className="min-w-0 cursor-pointer truncate text-start hover:underline"
            onClick={() => useRightPanelStore.getState().openFile(threadRef, skill.path)}
          />
        }
        label={skill.description}
        disabled={skill.description === ""}
      >
        {skill.name}
      </SharedTooltipTrigger>
      <span className="ms-auto shrink-0 text-muted-foreground tabular-nums">
        {gt`${plural({ count: skill.uses }, { one: part`${{ count: skill.uses }} use`, other: part`${{ count: skill.uses }} uses` })}`}
      </span>
      {canDelete ? (
        <Button
          size="icon-xs"
          variant="ghost-destructive"
          aria-label={gt`Delete ${{ name: skill.name }}`}
          disabled={deleting}
          onClick={() => void confirmDelete()}
        >
          <Trash2Icon />
        </Button>
      ) : null}
    </li>
  );
}

const ACTIVITY_PAGE = 50;
// The most runs the server lists at once.
const ACTIVITY_MAX = 500;

function BotActivitySection({
  entry,
  roomy = false,
}: {
  readonly entry: EnvironmentBot;
  /** Larger text and spacing, and more runs on request, where there is room for them. */
  readonly roomy?: boolean;
}) {
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const reveal = useRevealInBotChat(scopeThreadRef(entry.environmentId, entry.bot.threadId));
  const [limit, setLimit] = useState(ACTIVITY_PAGE);
  const activity = useEnvironmentQuery(
    serverEnvironment.botActivity({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, limit },
    }),
  );
  if (activity.data === null) return <BotListWaiting query={activity} />;
  if (activity.data.entries.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        <T>No runs on its own yet.</T>
      </p>
    );
  }
  const hasMore = roomy && activity.data.entries.length >= limit && limit < ACTIVITY_MAX;
  return (
    <>
      <ul className={roomy ? "space-y-3" : "space-y-1.5"}>
        {quietRunsMerged(activity.data.entries).map(({ run, quiet }) => (
          <ActivityRow
            key={run.id}
            run={run}
            quietRuns={quiet}
            roomy={roomy}
            onOpen={
              run.runId === null || (run.outcome !== "replied" && run.outcome !== "failed")
                ? null
                : () =>
                    reveal(
                      run.outcome === "failed"
                        ? `bot-run-failed:${run.runId}`
                        : `bot-run:${run.runId}`,
                    )
            }
            timestamp={
              run.skipCount !== undefined && run.finishedAt !== null
                ? `${formatShortTimestamp(run.startedAt, timestampFormat)} - ${formatShortTimestamp(run.finishedAt, timestampFormat)}`
                : formatShortTimestamp(run.startedAt, timestampFormat)
            }
          />
        ))}
      </ul>
      {hasMore ? (
        <Button
          size="sm"
          variant="ghost-muted"
          className="mt-3"
          onClick={() => setLimit(Math.min(limit + ACTIVITY_PAGE * 2, ACTIVITY_MAX))}
        >
          <T>Show more</T>
        </Button>
      ) : null}
    </>
  );
}

/** Runs in a row that had nothing to report, as one: the newest, and how many there were. */
function quietRunsMerged(runs: ReadonlyArray<BotActivityEntry>) {
  const rows: Array<{ run: BotActivityEntry; quiet: number }> = [];
  for (const run of runs) {
    const last = rows.at(-1);
    if (run.outcome !== "stayed_quiet") rows.push({ run, quiet: 0 });
    else if (last !== undefined && last.quiet > 0) last.quiet += 1;
    else rows.push({ run, quiet: 1 });
  }
  return rows;
}

function ActivityRow({
  run,
  quietRuns,
  timestamp,
  roomy,
  onOpen,
}: {
  readonly run: BotActivityEntry;
  /** How many runs with nothing to report this row stands for. */
  readonly quietRuns: number;
  readonly timestamp: string;
  readonly roomy: boolean;
  /** Goes to what it said, or why it failed, in the chat; null when neither is there. */
  readonly onOpen: (() => void) | null;
}) {
  const gt = useGT();
  const bots = useEnvironmentBots();
  // Another bot's request names that bot, as long as it still exists.
  const asker =
    run.fromBotId === null ? undefined : bots.find((entry) => entry.bot.id === run.fromBotId);
  const remoteAsker =
    run.fromRemoteBot === undefined
      ? undefined
      : `${run.fromRemoteBot.name} (${run.fromRemoteBot.machine})`;
  const trigger = {
    routine: gt({ context: "what started a bot's run" })`Routine`,
    webhook: gt({ context: "what started a bot's run" })`From another app`,
    bot_message: gt({ context: "what started a bot's run" })`Bot message`,
    task: gt({ context: "what started a bot's run" })`A helper finished`,
    session: gt({ context: "what started a bot's run" })`Session update`,
    pr: gt({ context: "what started a bot's run" })`Pull request`,
    tag: gt({ context: "what started a bot's run" })`Tagged in a session`,
    reaction: gt({ context: "what started a bot's run" })`Your reaction`,
    brief: gt({ context: "what started a bot's run" })`Morning brief`,
    glance: gt({ context: "what started a bot's run" })`Looked at your screen`,
  }[run.trigger];
  const outcome = {
    running: gt({ context: "bot run outcome" })`Running`,
    replied: gt({ context: "bot run outcome" })`Replied`,
    answered: gt({ context: "bot run outcome, a reply sent to another bot" })`Answered a bot`,
    acted: gt({ context: "something a bot did to a session it manages" })`Worked on a session`,
    stayed_quiet:
      quietRuns > 1
        ? gt`Checked ${{ count: quietRuns }} times, nothing to report`
        : gt({ context: "bot run outcome" })`Nothing to report`,
    failed: gt({ context: "bot run outcome" })`Failed`,
    skipped:
      run.skipCount === undefined
        ? gt({ context: "bot run outcome" })`Skipped`
        : gt({
            context: "bot run outcome",
          })`${plural({ count: run.skipCount }, { one: part`Skipped ${{ count: run.skipCount }} time`, other: part`Skipped ${{ count: run.skipCount }} times` })}`,
  }[run.outcome];
  return (
    <li className={roomy ? "text-sm" : "text-xs"}>
      <div className={cn("flex items-baseline", roomy ? "gap-2" : "gap-1.5")}>
        {onOpen === null ? (
          <span className="font-medium">{outcome}</span>
        ) : (
          <button
            type="button"
            className="cursor-pointer font-medium hover:underline"
            onClick={onOpen}
          >
            {outcome}
          </button>
        )}
        <span className="text-muted-foreground">
          {/* An action on a session is the bot's own doing; nothing woke it. */}
          {run.outcome === "acted" || quietRuns > 1
            ? timestamp
            : `${asker?.bot.name ?? remoteAsker ?? trigger} · ${timestamp}`}
        </span>
      </div>
      {run.reason && quietRuns < 2 ? (
        <p className={cn("text-muted-foreground", roomy && "mt-0.5")}>{run.reason}</p>
      ) : null}
    </li>
  );
}

// The card lists the newest few; the bot's thread shows every one.
const SUBAGENTS_LISTED = 10;
const ACTIVE_SUBAGENT_STATUSES = new Set(["pending", "running", "waiting"]);

function BotSessionsSection({ entry }: { readonly entry: EnvironmentBot }) {
  const sessions = useBotSessionStates(entry);
  const projection = useQuietThreadProjection(
    scopeThreadRef(entry.environmentId, entry.bot.threadId),
  )?.projection;
  const subagents = (projection?.subagents ?? [])
    .toSorted((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, SUBAGENTS_LISTED);
  const watchAll = entry.bot.watchAll !== "off";
  if (sessions.length === 0 && subagents.length === 0 && !watchAll) {
    return <NoSessions />;
  }
  return (
    <ul className="space-y-1">
      {watchAll ? <WatchAllRow entry={entry} /> : null}
      {sessions.toSorted(bySessionStatus).map((state) => (
        <BotSessionRow key={state.session.threadId} entry={entry} state={state} />
      ))}
      {subagents.map((subagent) => (
        <BotSubagentRow key={subagent.id} entry={entry} subagent={subagent} />
      ))}
    </ul>
  );
}

/** Starts a message to the bot in its composer, for the user to finish. */
function useStartBotMessage() {
  const composer = useComposerHandleContext();
  return (text: string) => {
    composer?.current?.insertTextAtEnd(text, { ensureLeadingBoundary: true });
    composer?.current?.focusAtEnd();
  };
}

function NoSessions() {
  const gt = useGT();
  const startMessage = useStartBotMessage();
  return (
    <div className="space-y-2">
      <p className="text-xs text-muted-foreground">
        <T>No sessions yet</T>
      </p>
      <Button
        size="xs"
        variant="outline"
        onClick={() =>
          startMessage(
            gt({
              context: "start of a message to a bot; a project's name follows",
            })`Start a session in `,
          )
        }
      >
        <T>Start a session</T>
      </Button>
    </div>
  );
}

/** Shown while the bot is woken by every session on its machine, with the way to turn it off. */
function WatchAllRow({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const [saving, setSaving] = useState(false);
  const turnOff = async () => {
    setSaving(true);
    const result = await updateBot({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, watchAll: "off" },
    });
    setSaving(false);
    toastBotFailure(gt`Could not stop watching`, result, m);
  };
  return (
    <li className="flex items-center gap-1.5 text-xs text-muted-foreground">
      <EyeIcon className="size-3 shrink-0" />
      <span className="min-w-0 truncate">
        <T>Follows every session on this machine</T>
      </span>
      <Button
        size="xs"
        variant="ghost-muted"
        className="ms-auto"
        disabled={saving || !canUpdate}
        onClick={() => void turnOff()}
      >
        <T context="verb, stops a bot watching every session">Turn off</T>
      </Button>
    </li>
  );
}

function SessionListRow(props: {
  readonly kind: string;
  readonly title: string;
  readonly open: ScopedThreadRef | null;
  readonly model: string | null;
  readonly status: string | null;
  readonly onStop: (() => void) | null;
  readonly stopDisabled: boolean;
  readonly watch: {
    readonly onStop: () => void;
    readonly onEditGoal: () => void;
    readonly disabled: boolean;
    readonly editDisabled: boolean;
  } | null;
  /** A second, muted line, such as a watch's goal. */
  readonly detail?: string | null;
}) {
  const gt = useGT();
  const stopWatchingLabel = gt`Stop watching`;
  const editGoalLabel = gt`Edit goal`;
  return (
    <li className="text-xs">
      <div className="flex items-baseline gap-1.5">
        <span className="shrink-0 text-muted-foreground">{props.kind}</span>
        {props.open === null ? (
          <span className="min-w-0 truncate">{props.title}</span>
        ) : (
          <Link
            to="/$environmentId/$threadId"
            params={buildThreadRouteParams(props.open)}
            className="min-w-0 truncate hover:underline"
          >
            {props.title}
          </Link>
        )}
        {props.model === null ? null : (
          <span className="shrink-0 text-muted-foreground">{props.model}</span>
        )}
        {props.status === null ? null : (
          <span className="shrink-0 text-muted-foreground">{props.status}</span>
        )}
        {props.watch === null ? null : (
          <>
            <span className="inline-flex shrink-0 items-center gap-1 self-center text-muted-foreground">
              <EyeIcon className="size-3" />
              <T context="a bot is woken when this session changes">Watching</T>
            </span>
            <SharedTooltipTrigger
              render={
                <Button
                  size="icon-xs"
                  variant="ghost-muted"
                  className="ms-auto self-center"
                  disabled={props.watch.editDisabled}
                  aria-label={editGoalLabel}
                  onClick={props.watch.onEditGoal}
                />
              }
              label={editGoalLabel}
            >
              <PencilIcon />
            </SharedTooltipTrigger>
            <SharedTooltipTrigger
              render={
                <Button
                  size="icon-xs"
                  variant="ghost-muted"
                  className="self-center"
                  disabled={props.watch.disabled}
                  aria-label={stopWatchingLabel}
                  onClick={props.watch.onStop}
                />
              }
              label={stopWatchingLabel}
            >
              <EyeOffIcon />
            </SharedTooltipTrigger>
          </>
        )}
        {props.onStop === null ? null : (
          <Button
            size="xs"
            variant="ghost-muted"
            className={props.watch === null ? "ms-auto" : undefined}
            disabled={props.stopDisabled}
            onClick={props.onStop}
          >
            <T context="verb, stops a running session">Stop</T>
          </Button>
        )}
      </div>
      {props.detail ? (
        <SharedTooltipTrigger
          render={<p className="truncate text-muted-foreground" />}
          label={props.detail}
        >
          {props.detail}
        </SharedTooltipTrigger>
      ) : null}
    </li>
  );
}

/** A model as the composer's model picker names it; its id when its provider does not list it. */
function useModelLabel(
  environmentId: EnvironmentId,
  model: { readonly slug: string; readonly instanceId: string } | null,
) {
  const providers =
    useAtomValue(serverEnvironment.providersValueAtom(environmentId)) ?? EMPTY_SERVER_PROVIDERS;
  if (model === null) return null;
  const provider = providers.find((candidate) => candidate.instanceId === model.instanceId);
  const listed = provider?.models.find((candidate) => candidate.slug === model.slug);
  return listed === undefined ? model.slug : getTriggerDisplayModelName(listed, provider?.driver);
}

function BotSessionRow({
  entry,
  state,
}: {
  readonly entry: EnvironmentBot;
  readonly state: BotSessionState;
}) {
  const gt = useGT();
  const m = useMessages();
  const { ref, session } = state;
  const machine = session.machine ?? null;
  const shell = useQuietThreadShell(ref);
  const { stop, disabled } = useStopTurn(ref.environmentId);
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching);
  const canStopWatching = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(entry.environmentId),
  );
  const canEditGoal = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(entry.environmentId),
  );
  const [unwatching, setUnwatching] = useState(false);
  const onStopWatching = async () => {
    setUnwatching(true);
    const result = await stopWatching({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, threadId: session.threadId },
    });
    setUnwatching(false);
    toastBotFailure(gt`Could not stop watching`, result, m);
  };
  const model = useModelLabel(
    ref.environmentId,
    shell === null
      ? null
      : { slug: shell.modelSelection.model, instanceId: shell.modelSelection.instanceId },
  );
  // Without that machine here, only the bot's own machine says that the session is at work.
  const outOfReach = state.status === null && session.activity != null && machine !== null;
  // A settled thread can leave the shell snapshot; it still opens from here.
  const status = {
    "needs-input": gt({ context: "status of a session a bot started" })`Needs you`,
    working: gt({ context: "status of a session a bot started" })`Working`,
    done: gt({ context: "status of a session a bot started" })`Done`,
    failed: gt({ context: "status of a session a bot started" })`Failed`,
    stopped: gt({ context: "status of a session a bot started" })`Stopped`,
    none: null,
  }[outOfReach ? "working" : (state.status ?? "none")];
  const followUps = session.followUpsToday;
  const watchDetail = session.watching
    ? [
        session.goal,
        followUps > 0
          ? gt`${plural({ count: followUps }, { one: part`${{ count: followUps }} follow-up today`, other: part`${{ count: followUps }} follow-ups today` })}`
          : null,
      ]
        .filter((part): part is string => typeof part === "string" && part.length > 0)
        .join(" · ")
    : null;
  return (
    <SessionListRow
      kind={gt({ context: "a thread a bot started in a project" })`Session`}
      title={state.title}
      open={ref}
      model={model}
      status={[status, machine].filter((part) => part !== null).join(" · ") || null}
      onStop={state.status === "working" ? () => void stop({ threadId: session.threadId }) : null}
      stopDisabled={disabled}
      watch={
        session.watching
          ? {
              onStop: () => void onStopWatching(),
              onEditGoal: () =>
                openBotDialog({ kind: "watch", threadRef: ref, botId: entry.bot.id }),
              disabled: unwatching || !canStopWatching,
              editDisabled: !canEditGoal,
            }
          : null
      }
      detail={outOfReach ? gt`Stop it on ${{ machine }}` : watchDetail}
    />
  );
}

function BotSubagentRow({
  entry,
  subagent,
}: {
  readonly entry: EnvironmentBot;
  readonly subagent: OrchestrationV2Subagent;
}) {
  const gt = useGT();
  const { stop, disabled } = useStopTurn(entry.environmentId);
  const active = ACTIVE_SUBAGENT_STATUSES.has(subagent.status);
  const slug = subagent.executedModel ?? subagent.model;
  const model = useModelLabel(
    entry.environmentId,
    slug === null ? null : { slug, instanceId: subagent.providerInstanceId },
  );
  const status = active
    ? gt({ context: "status of a session a bot started" })`Working`
    : subagent.status === "completed"
      ? gt({ context: "status of a session a bot started" })`Done`
      : subagent.status === "idle"
        ? null
        : subagent.status === "failed"
          ? gt({ context: "status of a session a bot started" })`Failed`
          : gt({ context: "status of a session a bot started" })`Stopped`;
  return (
    <SessionListRow
      kind={gt({ context: "a child agent a bot handed work to" })`Helper`}
      title={subagent.title ?? gt({ context: "a child agent with no title" })`Helper`}
      // A provider's own subagent lives inside the bot's thread; a delegate has its own.
      open={
        subagent.childThreadId === null
          ? null
          : scopeThreadRef(entry.environmentId, subagent.childThreadId)
      }
      model={model}
      status={status}
      onStop={
        active ? () => void stop({ threadId: subagent.threadId, subagentId: subagent.id }) : null
      }
      stopDisabled={disabled}
      watch={null}
    />
  );
}

// The card has no scope picker: routines are listed for every project, as in Automations.
const ALL_SCOPE = {};
const ignoreScopeChange = () => {};

function BotRoutinesSection({ entry }: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const [editing, setEditing] = useState<{ readonly task: ScheduledTask | null } | null>(null);
  const canAdd = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(entry.environmentId),
  );
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId: entry.environmentId, input: {} }),
    m,
  );
  const routines = tasks.data === null ? null : botRoutines(tasks.data.tasks, entry.bot.threadId);
  return (
    <div className="space-y-2">
      <ul className="space-y-1">
        <MorningBriefRow entry={entry} />
        {routines?.map((routine) => (
          <BotRoutineRow
            key={routine.task.id}
            entry={entry}
            routine={routine}
            onEdit={() => setEditing({ task: routine.task })}
          />
        ))}
      </ul>
      {routines === null ? <BotListWaiting query={tasks} /> : null}
      <Button
        size="xs"
        variant="outline"
        disabled={!canAdd}
        onClick={() => setEditing({ task: null })}
      >
        <T>Add a routine</T>
      </Button>
      {editing === null ? null : (
        <SettingsScopeProvider search={ALL_SCOPE} onChange={ignoreScopeChange}>
          <ScheduledTaskEditorDialog
            initialEnvironmentId={entry.environmentId}
            task={editing.task}
            thread={{ projectId: entry.bot.projectId, threadId: entry.bot.threadId }}
            onClose={() => setEditing(null)}
          />
        </SettingsScopeProvider>
      )}
    </div>
  );
}

/** What it did while the user was away, told at a set time each day. */
function MorningBriefRow({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  const [saving, setSaving] = useState(false);
  const time = entry.bot.morningBrief?.time ?? null;
  const save = async (morningBrief: Bot["morningBrief"]) => {
    setSaving(true);
    const result = await updateBot({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, morningBrief },
    });
    setSaving(false);
    toastBotFailure(gt`Could not save the morning brief`, result, m);
  };
  return (
    <li className="flex min-h-8 items-center gap-1.5 text-xs">
      <span className="min-w-0 flex-1 truncate">
        <T>Morning brief</T>
      </span>
      {time === null ? null : (
        <DraftInput
          type="time"
          size="sm"
          className="w-28"
          value={time}
          disabled={!canUpdate}
          aria-label={gt`Morning brief time`}
          onCommit={(next) => {
            const brief = localMorningBrief(next);
            if (brief !== null) void save(brief);
          }}
        />
      )}
      <Switch
        checked={time !== null}
        disabled={saving || !canUpdate}
        aria-label={gt`Morning brief`}
        onCheckedChange={(checked) =>
          void save(checked ? localMorningBrief(DEFAULT_MORNING_BRIEF_TIME) : null)
        }
      />
    </li>
  );
}

function BotRoutineRow({
  entry,
  routine,
  onEdit,
}: {
  readonly entry: EnvironmentBot;
  readonly routine: BotRoutine;
  readonly onEdit: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const locale = useLocale();
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const { environmentId } = entry;
  const { task } = routine;
  const setEnabled = useAtomCommand(serverEnvironment.setScheduledTaskEnabled);
  const run = useAtomCommand(serverEnvironment.runScheduledTaskNow);
  const remove = useAtomCommand(serverEnvironment.deleteScheduledTask);
  const upsert = useAtomCommand(serverEnvironment.upsertScheduledTask);
  const canOperate = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(environmentId),
  );
  const [busy, setBusy] = useState(false);
  const input = { environmentId, input: { id: task.id } };

  const toggle = async () => {
    setBusy(true);
    const result = await setEnabled({
      environmentId,
      input: { id: task.id, enabled: !task.enabled },
    });
    setBusy(false);
    toastBotFailure(gt`Could not save it`, result, m);
  };
  const runNow = async () => {
    setBusy(true);
    const result = await run(input);
    setBusy(false);
    toastBotFailure(gt`Could not run it`, result, m);
  };
  const deleteRoutine = async () => {
    const { schedule } = task;
    if (schedule.type === "webhook") {
      // Its address cannot be brought back, so this one asks first.
      const confirmed = await requestConfirmDialog(
        gt`Delete the routine "${{ title: task.title }}"?`,
        { variant: "destructive", confirmLabel: gt`Delete` },
      );
      if (confirmed !== true) return;
    }
    setBusy(true);
    const result = await remove(input);
    setBusy(false);
    if (result._tag === "Failure") {
      toastBotFailure(gt`Could not delete the routine`, result, m);
      return;
    }
    if (schedule.type === "webhook") return;
    toastBotUndo(
      gt`Routine deleted`,
      gt({ context: "brings back what was deleted" })`Undo`,
      () =>
        void upsert({
          environmentId,
          input: {
            id: task.id,
            title: task.title,
            prompt: task.prompt,
            enabled: task.enabled,
            schedule,
            projectId: task.projectId,
            threadId: task.threadId,
            ...(task.threadMode === undefined ? {} : { threadMode: task.threadMode }),
            sendMode: task.sendMode,
            workspaceStrategy: task.workspaceStrategy,
            modelSelection: task.modelSelection,
            runtimeMode: task.runtimeMode,
            interactionMode: task.interactionMode,
            ...(task.gateScript === undefined ? {} : { gateScript: task.gateScript }),
          },
        }).then((restored) => toastBotFailure(gt`Could not bring the routine back`, restored, m)),
    );
  };

  const lastTime =
    routine.lastRunAt === null
      ? ""
      : formatDayAwareTimestamp(routine.lastRunAt, timestampFormat, undefined, undefined, m);
  const lastResult = {
    never: null,
    queued: gt({ context: "scheduled task run status" })`Queued`,
    running: gt({ context: "bot run outcome" })`Running`,
    succeeded: gt({ context: "a routine's last run" })`Done ${{ time: lastTime }}`,
    failed: gt({ context: "a routine's last run" })`Failed ${{ time: lastTime }}`,
  }[routine.lastResult];
  const detail = [
    scheduleLabel(task.schedule, timestampFormat, undefined, undefined, m, locale),
    lastResult,
  ]
    .filter((text) => text !== null)
    .join(" · ");
  return (
    <li className="flex items-center gap-1.5 text-xs">
      <div className="min-w-0 flex-1 py-0.5">
        <button
          type="button"
          className="block max-w-full cursor-pointer truncate text-start hover:underline"
          onClick={onEdit}
        >
          {task.title}
        </button>
        <SharedTooltipTrigger
          render={
            <p
              className={cn(
                "truncate text-2xs tabular-nums",
                routine.lastResult === "failed" ? "text-destructive" : "text-muted-foreground",
              )}
            />
          }
          label={routine.lastError ?? detail}
        >
          {detail}
        </SharedTooltipTrigger>
      </div>
      <Switch
        checked={task.enabled}
        disabled={busy || !canOperate}
        aria-label={gt`Enable ${{ title: task.title }}`}
        onCheckedChange={() => void toggle()}
      />
      <Menu>
        <MenuTrigger
          render={
            <Button
              size="icon-xs"
              variant="ghost-muted"
              disabled={busy || !canOperate}
              aria-label={gt`Actions for ${{ title: task.title }}`}
            />
          }
        >
          <EllipsisIcon />
        </MenuTrigger>
        <MenuPopup align="end">
          {task.schedule.type === "webhook" ? null : (
            <MenuItem onClick={() => void runNow()}>
              <PlayIcon />
              <T>Run now</T>
            </MenuItem>
          )}
          <MenuItem onClick={onEdit}>
            <PencilIcon />
            <T>Edit</T>
          </MenuItem>
          <MenuItem variant="destructive" onClick={() => void deleteRoutine()}>
            <Trash2Icon />
            <T>Delete</T>
          </MenuItem>
        </MenuPopup>
      </Menu>
    </li>
  );
}
