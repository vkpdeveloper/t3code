import { useAtomValue } from "@effect/atom-react";
import { botLiveActivity, type BotLiveActivity } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type {
  BotActivityEntry,
  BotArtifactEntry,
  BotMemoryNote,
  BotSession,
  EnvironmentId,
  NodeId,
  OrchestrationV2Subagent,
  ScopedThreadRef,
  ThreadId,
  ScheduledTask,
} from "@t3tools/contracts";
import { T, useGT, useMessages, Var } from "gt-react";
import {
  DownloadIcon,
  FileIcon,
  FolderIcon,
  PanelRightIcon,
  PauseIcon,
  PlayIcon,
  SettingsIcon,
  PawPrintIcon,
  Trash2Icon,
} from "lucide-react";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";

import { useAssetUrlRefresh, useAssetUrlState } from "../../assets/assetUrls";
import { useClientSettings } from "../../hooks/useSettings";
import { useRightPanelStore } from "../../rightPanelStore";
import { appAtomRegistry } from "../../rpc/atomRegistry";
import { botPanelOpenAtom, type EnvironmentBot, openBotDialog } from "../../state/bots";
import { botPetEnvironment } from "../../state/botPets";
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
import { getTriggerDisplayModelName } from "../chat/providerIconUtils";
import { Button } from "../ui/button";
import { CollapsibleSectionHeader } from "../ui/collapsible-section-header";
import { ScheduledTaskEditorDialog } from "../settings/ScheduledTasksSettings";
import { SettingsScopeProvider } from "../settings/SettingsScopeContext";
import { Input } from "../ui/input";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotUiToggle } from "./BotUi";
import { BotSecretsSection } from "./BotSecretsSection";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";
import { useBotPresence } from "./useBotPresence";

const IMAGE_FILE = /\.(png|jpe?g|gif|webp|avif|svg)$/i;

function useLiveActivity(entry: EnvironmentBot): BotLiveActivity | null {
  const presenceRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const shell = useQuietThreadShell(presenceRef);
  const items = useQuietThreadVisibleTurnItems(presenceRef);
  return botLiveActivity(items, shell?.runtime?.activeRunId ?? null);
}

/** The bot's name, reacting pet and controls, above its normal chat. */
export function BotThreadBar({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const live = useLiveActivity(entry);
  const { pet, state, reacting } = useBotPresence(entry, { hovered, live });
  const [teaching, setTeaching] = useState(false);
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(entry.environmentId));
  const panelOpen = useAtomValue(botPanelOpenAtom);
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused);
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  return (
    <div className="flex shrink-0 items-center gap-2 border-b border-border/60 px-3 py-1.5 sm:px-5">
      <span onPointerEnter={() => setHovered(true)} onPointerLeave={() => setHovered(false)}>
        <BotPetAvatar pet={pet} state={state} size={32} animate={hovered || reacting} />
      </span>
      <span className="min-w-0 flex-1 truncate text-sm font-medium">
        <Var>{entry.bot.name}</Var>
        {entry.bot.paused ? (
          <span className="ms-2 text-xs font-normal text-muted-foreground">
            <T>Paused</T>
          </span>
        ) : null}
      </span>
      <Button
        size="icon-sm"
        variant="ghost-muted"
        disabled={!canOperate}
        aria-label={entry.bot.paused ? gt`Resume bot` : gt`Pause bot`}
        onClick={() =>
          void setPaused({
            environmentId: entry.environmentId,
            input: { botId: entry.bot.id, paused: !entry.bot.paused },
          })
        }
      >
        {entry.bot.paused ? <PlayIcon /> : <PauseIcon />}
      </Button>
      <Button
        size="icon-sm"
        variant="ghost-muted"
        disabled={!canTeach}
        aria-label={gt`Teach a motion`}
        onClick={() => setTeaching(true)}
      >
        <PawPrintIcon />
      </Button>
      <TeachMotionDialog
        environmentId={entry.environmentId}
        petId={pet.id}
        open={teaching}
        onOpenChange={setTeaching}
      />
      <Button
        size="icon-sm"
        variant="ghost-muted"
        aria-label={gt`Bot settings`}
        onClick={() =>
          openBotDialog({
            kind: "settings",
            environmentId: entry.environmentId,
            botId: entry.bot.id,
          })
        }
      >
        <SettingsIcon />
      </Button>
      <BotUiToggle entry={entry} />
      <Button
        size="icon-sm"
        variant="ghost-muted"
        aria-label={panelOpen ? gt`Hide bot panel` : gt`Show bot panel`}
        aria-pressed={panelOpen}
        onClick={() => appAtomRegistry.set(botPanelOpenAtom, !panelOpen)}
      >
        <PanelRightIcon />
      </Button>
    </div>
  );
}

export function BotSidePanel({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  return (
    <aside
      aria-label={gt`Bot panel`}
      // Over the chat on a phone, beside it from the small breakpoint up.
      className="absolute inset-y-0 end-0 z-20 flex w-full flex-col overflow-y-auto border-s border-border/60 bg-background px-2 py-2 sm:static sm:w-80 sm:shrink-0"
    >
      <PanelSection title={gt`Memory`}>
        <BotMemorySection entry={entry} />
      </PanelSection>
      <PanelSection title={gt`Artifacts`}>
        <BotArtifactsSection entry={entry} />
      </PanelSection>
      <PanelSection title={gt`Sessions`}>
        <BotSessionsSection entry={entry} />
      </PanelSection>
      <PanelSection title={gt`Activity`}>
        <BotActivitySection entry={entry} />
      </PanelSection>
      <PanelSection title={gt`Routines`}>
        <BotRoutinesSection entry={entry} />
      </PanelSection>
      <PanelSection title={gt`Secrets`}>
        <BotSecretsSection entry={entry} />
      </PanelSection>
    </aside>
  );
}

function PanelSection({
  title,
  children,
}: {
  readonly title: string;
  readonly children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  return (
    <section>
      <CollapsibleSectionHeader
        variant="panel"
        expanded={expanded}
        onClick={() => setExpanded(!expanded)}
      >
        {title}
      </CollapsibleSectionHeader>
      {expanded ? <div className="px-2 pt-1 pb-3">{children}</div> : null}
    </section>
  );
}

function BotMemorySection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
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

function BotActivitySection({ entry }: { readonly entry: EnvironmentBot }) {
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const activity = useEnvironmentQuery(
    serverEnvironment.botActivity({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, limit: 50 },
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
  return (
    <ul className="space-y-1.5">
      {activity.data.entries.map((run) => (
        <ActivityRow
          key={run.id}
          run={run}
          timestamp={formatShortTimestamp(run.startedAt, timestampFormat)}
        />
      ))}
    </ul>
  );
}

function ActivityRow({
  run,
  timestamp,
}: {
  readonly run: BotActivityEntry;
  readonly timestamp: string;
}) {
  const gt = useGT();
  const trigger = {
    routine: gt({ context: "what started a bot's run" })`Routine`,
    webhook: gt({ context: "what started a bot's run" })`Webhook`,
    bot_message: gt({ context: "what started a bot's run" })`Bot message`,
    task: gt({ context: "what started a bot's run" })`Subagent result`,
    session: gt({ context: "what started a bot's run" })`Session update`,
    pr: gt({ context: "what started a bot's run" })`Pull request`,
    ui: gt({ context: "what started a bot's run: a press in the bot's own page" })`UI`,
  }[run.trigger];
  const outcome = {
    running: gt({ context: "bot run outcome" })`Running`,
    replied: gt({ context: "bot run outcome" })`Replied`,
    answered: gt({ context: "bot run outcome, a reply sent to another bot" })`Answered a bot`,
    acted: gt({ context: "something a bot did to a session it manages" })`Session`,
    stayed_quiet: gt({ context: "bot run outcome" })`Stayed quiet`,
    failed: gt({ context: "bot run outcome" })`Failed`,
    skipped: gt({ context: "bot run outcome" })`Skipped`,
  }[run.outcome];
  return (
    <li className="text-xs">
      <div className="flex items-baseline gap-1.5">
        <span className="font-medium">{outcome}</span>
        <span className="text-muted-foreground">
          {trigger} · {timestamp}
        </span>
      </div>
      {run.reason ? <p className="text-muted-foreground">{run.reason}</p> : null}
    </li>
  );
}

// The panel lists the newest few; the bot's thread shows every one.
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
  if (sessions.length === 0 && subagents.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        <T>No sessions. Ask the bot to start one in a project.</T>
      </p>
    );
  }
  return (
    <ul className="space-y-1">
      {sessions.map((session) => (
        <BotSessionRow key={session.threadId} entry={entry} session={session} />
      ))}
      {subagents.map((subagent) => (
        <BotSubagentRow key={subagent.id} entry={entry} subagent={subagent} />
      ))}
    </ul>
  );
}

function useStopTurn(entry: EnvironmentBot) {
  const interruptTurn = useAtomCommand(threadEnvironment.interruptTurn);
  // Stopping needs the operate access the bot's own controls need.
  const canStop = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(entry.environmentId));
  const [stopping, setStopping] = useState(false);
  const stop = async (input: { readonly threadId: ThreadId; readonly subagentId?: NodeId }) => {
    setStopping(true);
    await interruptTurn({ environmentId: entry.environmentId, input });
    setStopping(false);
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
}) {
  return (
    <li className="flex items-baseline gap-1.5 text-xs">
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
      {props.onStop === null ? null : (
        <Button
          size="xs"
          variant="ghost-muted"
          className="ms-auto"
          disabled={props.stopDisabled}
          onClick={props.onStop}
        >
          <T context="verb, stops a running session">Stop</T>
        </Button>
      )}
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
  const ref = scopeThreadRef(entry.environmentId, session.threadId);
  const shell = useQuietThreadShell(ref);
  const { stop, disabled } = useStopTurn(entry);
  const model = useModelLabel(
    entry.environmentId,
    shell === null
      ? null
      : { slug: shell.modelSelection.model, instanceId: shell.modelSelection.instanceId },
  );
  // A settled thread can leave the shell snapshot; it still opens from here.
  const status =
    shell === null
      ? null
      : shell.hasPendingApprovals || shell.hasPendingUserInput
        ? gt({ context: "status of a session a bot started" })`Needs input`
        : shell.runtime?.activeRunId != null
          ? gt({ context: "status of a session a bot started" })`Working`
          : shell.latestRun?.status === "completed"
            ? gt({ context: "status of a session a bot started" })`Done`
            : shell.latestRun === null
              ? null
              : gt({ context: "status of a session a bot started" })`Stopped`;
  return (
    <SessionListRow
      kind={gt({ context: "a thread a bot started in a project" })`Session`}
      title={shell?.title ?? session.title}
      open={ref}
      model={model}
      status={status}
      onStop={
        shell?.runtime?.activeRunId != null ? () => void stop({ threadId: session.threadId }) : null
      }
      stopDisabled={disabled}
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
    />
  );
}

// The bot panel has no scope picker: routines are listed for every project, as in Automations.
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
            <li key={task.id} className="text-xs">
              <button
                type="button"
                className="cursor-pointer text-start hover:underline"
                onClick={() => setEditing({ task })}
              >
                {task.title}
              </button>
              {task.enabled ? null : (
                <span className="ms-1.5 text-muted-foreground">
                  <T>Paused</T>
                </span>
              )}
            </li>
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
