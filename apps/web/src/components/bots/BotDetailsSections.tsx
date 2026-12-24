import { useAtomValue } from "@effect/atom-react";
import { botChatActivity, type BotChatActivity } from "@t3tools/shared/botChatActivity";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentId, NodeId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type {
  BotActivityEntry,
  BotArtifactEntry,
  BotMemoryNote,
  BotSession,
  BotSkill,
} from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import type { ScheduledTask } from "@t3tools/contracts/scheduledTask";
import { part, plural, T, useGT, useMessages } from "gt-react";
import {
  Box,
  BrainIcon,
  ChevronRightIcon,
  CornerDownRightIcon,
  DownloadIcon,
  EyeIcon,
  EyeOffIcon,
  FileIcon,
  FolderIcon,
  HistoryIcon,
  KeyRoundIcon,
  PanelRightIcon,
  PauseIcon,
  PencilIcon,
  SunriseIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from "~/lib/icons";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { useAssetUrlRefresh, useAssetUrlState } from "../../assets/assetUrls";
import { requestConfirmDialog } from "../../confirmDialog";
import { useClientSettings } from "../../hooks/useSettings";
import { cn } from "../../lib/utils";
import { type BotPanelSection, useRightPanelStore } from "../../rightPanelStore";
import type { EnvironmentBot } from "../../state/botEntries";
import {
  type BotSessionState,
  openBotDialog,
  useBotForThread,
  useBotSessionStates,
  useEnvironmentBots,
} from "../../state/bots";
import { threadEnvironment } from "../../state/threads";
import {
  useQuietThreadProjection,
  useQuietThreadShell,
  useQuietThreadVisibleTurnItems,
} from "../../state/entities";
import { useEnvironmentQuery } from "../../state/query";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { formatShortTimestamp } from "../../timestampFormat";
import { useBotChatActivityLabel } from "../chat/BotChatTimelineRows";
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
import { revealTimelineRow } from "../chat/timelineRowReveal";
import { Button } from "../ui/button";
import { ScheduledRelativeLabel } from "../settings/ScheduledRelativeLabel";
import { ScheduledTaskEditorDialog } from "../settings/ScheduledTasksSettings";
import { SettingsScopeProvider } from "../settings/SettingsScopeContext";
import { Input } from "../ui/input";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure } from "./botFailureToast";
import { useBotOkCards } from "./BotOkCard";
import { BotSessionStatusIcon, useBotSessionPhrase } from "./BotSessionPill";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotShowWork } from "./botShowWork";
import { BotSecretsSection } from "./BotSecretsSection";
import { useBotPet } from "./petRegistry";

const IMAGE_FILE = /\.(png|jpe?g|gif|webp|avif|svg)$/i;

// A static row that does not open anything, two lines tall when it has a detail.
const STATIC_ROW_CLASS = cn(THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS, "flex items-center");
const LINK_ROW_CLASS = cn(THREAD_DETAILS_PANEL_ROW_CLASS, "flex h-auto min-h-8 items-center py-1");
// Lists that grow scroll inside the card; ThreadDetailsCard leaves them out of its fit.
const LIST_CLASS = "max-h-72 overflow-y-auto px-2.5 pt-1 pb-2";

/** What the bot is doing right now, and the subagents it has out. Hidden while it rests. */
export function BotNowSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const shell = useQuietThreadShell(ref);
  const items = useQuietThreadVisibleTurnItems(ref);
  const projection = useQuietThreadProjection(ref)?.projection;
  const activeRunId = shell?.runtime?.activeRunId ?? null;
  const activity = botChatActivity(items, activeRunId);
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
        {activeRunId === null ? null : <BotActivityNowRow entry={entry} activity={activity} />}
        {subagents.map((subagent) => (
          <li key={subagent.id}>
            <BotThreadRow
              open={
                subagent.childThreadId === null
                  ? null
                  : scopeThreadRef(entry.environmentId, subagent.childThreadId)
              }
              icon={<CornerDownRightIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
              title={subagent.title ?? gt({ context: "a child agent with no title" })`Subagent`}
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
  activity,
}: {
  readonly entry: EnvironmentBot;
  readonly activity: BotChatActivity | null;
}) {
  const gt = useGT();
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  return (
    <li className={STATIC_ROW_CLASS}>
      <BotPetAvatar pet={pet} state="thinking" size={16} hold className="shrink-0" />
      <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
        {/* Null while its reply streams into the chat. */}
        {activity === null ? (
          gt({ context: "what a bot is doing" })`Replying`
        ) : (
          <BotActivityLabel environmentId={entry.environmentId} activity={activity} />
        )}
      </span>
    </li>
  );
}

function BotActivityLabel(props: {
  readonly environmentId: EnvironmentId;
  readonly activity: BotChatActivity;
}) {
  return useBotChatActivityLabel(props.environmentId, props.activity);
}

/** Its cards waiting for an OK and the sessions waiting on the user. Hidden when nothing waits. */
export function BotNeedsYouSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const pendingCards = useBotOkCards(ref).filter((card) => card.answeredAt === null);
  const [showWork, setShowWork] = useBotShowWork(ref);
  const waiting = useBotSessionStates(entry).filter((state) => state.status === "needs-input");
  const pendingOks = entry.bot.pendingOks ?? pendingCards.length;
  if (pendingOks === 0 && waiting.length === 0) return null;
  const revealFirstCard = () => {
    const card = pendingCards[0];
    if (card === undefined) return;
    const rowId = `bot-ok:${card.id}`;
    if (!showWork) {
      revealTimelineRow(rowId);
      return;
    }
    // The cards live in the chat, which takes a frame to replace the full timeline.
    setShowWork(false);
    requestAnimationFrame(() => requestAnimationFrame(() => revealTimelineRow(rowId)));
  };
  return (
    <ThreadDetailsSection headingId="thread-details-bot-needs-you-heading" title={gt`Needs you`}>
      <ul className="m-0 list-none p-0">
        {pendingOks === 0 ? null : (
          <li>
            <button type="button" className={LINK_ROW_CLASS} onClick={revealFirstCard}>
              <TriangleAlertIcon
                aria-hidden
                className={cn(THREAD_DETAILS_PANEL_ICON_CLASS, "text-warning")}
              />
              <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
                {gt`${{ count: pendingOks }} waiting for your OK`}
              </span>
            </button>
          </li>
        )}
        {waiting.map((state) => (
          <li key={state.session.threadId}>
            <BotThreadRow
              open={state.ref}
              icon={<BotSessionStatusIcon state={state} />}
              title={state.title}
              detail={gt({ context: "status of a session a bot started" })`Needs input`}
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
    <div className={cn(STATIC_ROW_CLASS, "h-auto min-h-8 py-1")}>{body}</div>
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
        <p className="px-2.5 py-1 text-xs text-muted-foreground">
          <T>No sessions. Ask the bot to start one in a project.</T>
        </p>
      ) : (
        <ul className="m-0 list-none p-0">
          {states.slice(0, SESSIONS_SHOWN).map((state) => (
            <BotSessionSummaryRow key={state.session.threadId} state={state} />
          ))}
        </ul>
      )}
    </ThreadDetailsSection>
  );
}

/** Its routines with their next run, and its morning brief, which opens the bot's settings. */
export function BotRoutinesCardSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const brief = entry.bot.morningBrief;
  return (
    <ThreadDetailsSection headingId="thread-details-bot-routines-heading" title={gt`Routines`}>
      {brief === null ? null : (
        <button
          type="button"
          className={LINK_ROW_CLASS}
          onClick={() =>
            openBotDialog({
              kind: "settings",
              environmentId: entry.environmentId,
              botId: entry.bot.id,
            })
          }
        >
          <SunriseIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />
          <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
            <T>Morning brief</T>
          </span>
          <span className="shrink-0 text-xs font-normal text-muted-foreground tabular-nums">
            {brief.time}
          </span>
        </button>
      )}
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
  return (
    <BotDisclosure
      icon={<HistoryIcon aria-hidden className={THREAD_DETAILS_PANEL_ICON_CLASS} />}
      title={gt`Activity`}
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
      {memory.error ? <p className="text-xs text-destructive">{memory.error}</p> : null}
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
          <Input
            size="sm"
            value={draft}
            aria-label={gt`New note`}
            placeholder={gt`Add a note`}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button size="sm" type="submit" disabled={draft.trim() === ""}>
            <T>Add</T>
          </Button>
        </form>
      ) : null}
    </div>
  );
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
          <Input
            size="sm"
            value={editing}
            aria-label={gt`Note`}
            onChange={(event) => setEditing(event.target.value)}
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
            if (result._tag === "Success") onChanged();
            else toastBotFailure(gt`Could not delete the note`, result, m);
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
  if (artifacts.error) return <p className="text-xs text-destructive">{artifacts.error}</p>;
  if (artifacts.data === null) return null;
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
  if (skills.error) return <p className="text-xs text-destructive">{skills.error}</p>;
  if (skills.data === null) return null;
  if (skills.data.skills.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        <T>No skills yet. Ask the bot to build one, or to install one from skills.sh.</T>
      </p>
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
      gt`Delete the skill "${{ name: skill.name }}"? Its saved data stays.`,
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
  const [limit, setLimit] = useState(ACTIVITY_PAGE);
  const activity = useEnvironmentQuery(
    serverEnvironment.botActivity({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, limit },
    }),
  );
  if (activity.error) return <p className="text-xs text-destructive">{activity.error}</p>;
  if (activity.data === null) return null;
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
        {activity.data.entries.map((run) => (
          <ActivityRow
            key={run.id}
            run={run}
            roomy={roomy}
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

function ActivityRow({
  run,
  timestamp,
  roomy,
}: {
  readonly run: BotActivityEntry;
  readonly timestamp: string;
  readonly roomy: boolean;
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
    webhook: gt({ context: "what started a bot's run" })`Webhook`,
    bot_message: gt({ context: "what started a bot's run" })`Bot message`,
    task: gt({ context: "what started a bot's run" })`Subagent result`,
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
    acted: gt({ context: "something a bot did to a session it manages" })`Managed a session`,
    stayed_quiet: gt({ context: "bot run outcome" })`Stayed quiet`,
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
        <span className="font-medium">{outcome}</span>
        <span className="text-muted-foreground">
          {/* An action on a session is the bot's own doing; nothing woke it. */}
          {run.outcome === "acted"
            ? timestamp
            : `${asker?.bot.name ?? remoteAsker ?? trigger} · ${timestamp}`}
        </span>
      </div>
      {run.reason ? (
        <p className={cn("text-muted-foreground", roomy && "mt-0.5")}>{run.reason}</p>
      ) : null}
    </li>
  );
}

// The card lists the newest few; the bot's thread shows every one.
const SUBAGENTS_LISTED = 10;
const ACTIVE_SUBAGENT_STATUSES = new Set(["pending", "running", "waiting"]);

function BotSessionsSection({ entry }: { readonly entry: EnvironmentBot }) {
  const sessions = entry.bot.sessions ?? [];
  const projection = useQuietThreadProjection(
    scopeThreadRef(entry.environmentId, entry.bot.threadId),
  )?.projection;
  const subagents = (projection?.subagents ?? [])
    .toSorted((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, SUBAGENTS_LISTED);
  const watchAll = entry.bot.watchAll !== "off";
  if (sessions.length === 0 && subagents.length === 0 && !watchAll) {
    return (
      <p className="text-xs text-muted-foreground">
        <T>No sessions. Ask the bot to start one in a project.</T>
      </p>
    );
  }
  return (
    <ul className="space-y-1">
      {watchAll ? <WatchAllRow entry={entry} /> : null}
      {sessions.map((session) => (
        <BotSessionRow key={session.threadId} entry={entry} session={session} />
      ))}
      {subagents.map((subagent) => (
        <BotSubagentRow key={subagent.id} entry={entry} subagent={subagent} />
      ))}
    </ul>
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
        <T>Watching all sessions on this machine</T>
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

function useStopTurn(entry: EnvironmentBot) {
  const gt = useGT();
  const m = useMessages();
  const interruptTurn = useAtomCommand(threadEnvironment.interruptTurn);
  // Stopping needs the operate access the bot's own controls need.
  const canStop = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(entry.environmentId));
  const [stopping, setStopping] = useState(false);
  const stop = async (input: { readonly threadId: ThreadId; readonly subagentId?: NodeId }) => {
    setStopping(true);
    const result = await interruptTurn({ environmentId: entry.environmentId, input });
    setStopping(false);
    toastBotFailure(gt`Could not stop it`, result, m);
  };
  return { stop, disabled: stopping || !canStop };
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
  session,
}: {
  readonly entry: EnvironmentBot;
  readonly session: BotSession;
}) {
  const gt = useGT();
  const m = useMessages();
  // A session on a linked machine opens there, when this client is connected to it.
  const ref = scopeThreadRef(session.environmentId ?? entry.environmentId, session.threadId);
  const shell = useQuietThreadShell(ref);
  const { stop, disabled } = useStopTurn(entry);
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
    entry.environmentId,
    shell === null
      ? null
      : { slug: shell.modelSelection.model, instanceId: shell.modelSelection.instanceId },
  );
  // A settled thread can leave the shell snapshot; it still opens from here.
  const status =
    shell === null
      ? (session.machine ?? null)
      : shell.hasPendingApprovals || shell.hasPendingUserInput
        ? gt({ context: "status of a session a bot started" })`Needs input`
        : shell.runtime?.activeRunId != null
          ? gt({ context: "status of a session a bot started" })`Working`
          : shell.latestRun?.status === "completed"
            ? gt({ context: "status of a session a bot started" })`Done`
            : shell.latestRun === null
              ? null
              : gt({ context: "status of a session a bot started" })`Stopped`;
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
      title={shell?.title ?? session.title}
      open={ref}
      model={model}
      status={status}
      onStop={
        shell?.runtime?.activeRunId != null && session.environmentId === undefined
          ? () => void stop({ threadId: session.threadId })
          : null
      }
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
      detail={watchDetail}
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
  const { stop, disabled } = useStopTurn(entry);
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
        : gt({ context: "status of a session a bot started" })`Stopped`;
  return (
    <SessionListRow
      kind={gt({ context: "a child agent a bot handed work to" })`Subagent`}
      title={subagent.title ?? gt({ context: "a child agent with no title" })`Subagent`}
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
  const routines = (tasks.data?.tasks ?? []).filter((task) => task.threadId === entry.bot.threadId);
  return (
    <div className="space-y-2">
      {routines.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          <T>No routines. Ask the bot in chat, or add one.</T>
        </p>
      ) : (
        <ul className="space-y-1">
          {routines.map((task) => (
            <BotRoutineRow
              key={task.id}
              entry={entry}
              task={task}
              onEdit={() => setEditing({ task })}
            />
          ))}
        </ul>
      )}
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

function BotRoutineRow({
  entry,
  task,
  onEdit,
}: {
  readonly entry: EnvironmentBot;
  readonly task: ScheduledTask;
  readonly onEdit: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const remove = useAtomCommand(serverEnvironment.deleteScheduledTask);
  const canDelete = useAtomValue(
    serverEnvironment.deleteScheduledTask.permissionAtom(entry.environmentId),
  );
  const [deleting, setDeleting] = useState(false);
  const confirmDelete = async () => {
    const confirmed = await requestConfirmDialog(
      gt`Delete the routine "${{ title: task.title }}"?`,
      {
        variant: "destructive",
        confirmLabel: gt`Delete`,
      },
    );
    if (confirmed !== true) return;
    setDeleting(true);
    const result = await remove({ environmentId: entry.environmentId, input: { id: task.id } });
    setDeleting(false);
    toastBotFailure(gt`Could not delete the routine`, result, m);
  };
  return (
    <li className="flex items-baseline gap-1.5 text-xs">
      <button
        type="button"
        className="min-w-0 cursor-pointer truncate text-start hover:underline"
        onClick={onEdit}
      >
        {task.title}
      </button>
      <span className="shrink-0 text-muted-foreground">
        {!task.enabled ? (
          <T>Paused</T>
        ) : task.nextRunAt === null ? null : (
          <T>
            Next run <ScheduledRelativeLabel value={task.nextRunAt} />
          </T>
        )}
      </span>
      {canDelete ? (
        <Button
          size="icon-xs"
          variant="ghost-destructive"
          className="ms-auto self-center"
          aria-label={gt`Delete ${{ title: task.title }}`}
          disabled={deleting}
          onClick={() => void confirmDelete()}
        >
          <Trash2Icon />
        </Button>
      ) : null}
    </li>
  );
}
