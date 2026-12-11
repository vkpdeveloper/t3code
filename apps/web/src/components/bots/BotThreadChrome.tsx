import { useAtomValue } from "@effect/atom-react";
import {
  botLiveActivity,
  type BotLiveActivity,
  botPetCareMotion,
} from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type {
  BotActivityEntry,
  BotArtifactEntry,
  BotMemoryNote,
  BotPetBaseState,
  BotPetCare,
  BotSession,
  EnvironmentId,
  NodeId,
  OrchestrationV2Subagent,
  ScopedThreadRef,
  ThreadId,
  ScheduledTask,
} from "@t3tools/contracts";
import { part, plural, T, useGT, useMessages } from "gt-react";
import {
  BoneIcon,
  DownloadIcon,
  EllipsisIcon,
  MonitorIcon,
  EraserIcon,
  EyeIcon,
  EyeOffIcon,
  FileIcon,
  FolderIcon,
  HandHeartIcon,
  ListTreeIcon,
  MessagesSquareIcon,
  PanelBottomIcon,
  PanelRightIcon,
  PauseIcon,
  PlayIcon,
  SettingsIcon,
  PawPrintIcon,
  PencilIcon,
  TextSearchIcon,
  Trash2Icon,
  UserPlusIcon,
  XIcon,
} from "lucide-react";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";

import { useAssetUrlRefresh, useAssetUrlState } from "../../assets/assetUrls";
import { requestConfirmDialog } from "../../confirmDialog";
import { useClientSettings } from "../../hooks/useSettings";
import { useRightPanelStore } from "../../rightPanelStore";
import { appAtomRegistry } from "../../rpc/atomRegistry";
import {
  botPanelOpenAtom,
  type EnvironmentBot,
  openBotDialog,
  useEnvironmentBots,
} from "../../state/bots";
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
import { textDirection } from "../../textDirection";
import { formatShortTimestamp } from "../../timestampFormat";
import { GuestShareIndicator } from "../chat/GuestShareControls";
import { canShareWithGuestAtom } from "../chat/guestShareAvailability";
import { openGuestShareDialog } from "../chat/guestShareDialogState";
import { PanelLayoutControls, type PanelLayoutControlsProps } from "../chat/PanelLayoutControls";
import { getTriggerDisplayModelName } from "../chat/providerIconUtils";
import { Button } from "../ui/button";
import { CollapsibleSectionHeader } from "../ui/collapsible-section-header";
import { ScheduledRelativeLabel } from "../settings/ScheduledRelativeLabel";
import { ScheduledTaskEditorDialog } from "../settings/ScheduledTasksSettings";
import { SettingsScopeProvider } from "../settings/SettingsScopeContext";
import { Input } from "../ui/input";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuShortcut, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure } from "./botFailureToast";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotSecretsSection } from "./BotSecretsSection";
import { BotPetJobLine } from "./pets/PetJobStatus";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";
import { useBotPresence, useOpenGreeting } from "./useBotPresence";
import { putBotOnDesktop } from "./desktopPets/putBotOnDesktop";
import { useBotShowWork } from "./botShowWork";

const IMAGE_FILE = /\.(png|jpe?g|gif|webp|avif|svg)$/i;

function useLiveActivity(entry: EnvironmentBot): BotLiveActivity | null {
  const presenceRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const shell = useQuietThreadShell(presenceRef);
  const items = useQuietThreadVisibleTurnItems(presenceRef);
  return botLiveActivity(items, shell?.runtime?.activeRunId ?? null);
}

const WORKING_STATES = new Set<BotPetBaseState>(["thinking", "working", "talking", "searching"]);
const CARE_MS = 2_400;

/** A bot thread's header, in place of the normal thread header: its pet, name, status and controls. */
export function BotThreadHeader({
  entry,
  panelControls,
  onFindInThread,
}: {
  readonly entry: EnvironmentBot;
  readonly panelControls: PanelLayoutControlsProps;
  readonly onFindInThread?: ((threadRef: ScopedThreadRef) => void) | undefined;
}) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const live = useLiveActivity(entry);
  const opening = useOpenGreeting(entry);
  const { ref, pet, status, state, reacting, celebrating } = useBotPresence(entry, {
    hovered: hovered || opening,
    live,
  });
  // Feed or Pet plays one motion here only; nothing is saved.
  const [cared, setCared] = useState<{ readonly state: string; readonly key: number } | null>(null);
  const care = (kind: BotPetCare) => {
    const key = (cared?.key ?? 0) + 1;
    setCared({ state: botPetCareMotion(kind, pet), key });
    window.setTimeout(
      () => setCared((current) => (current?.key === key ? null : current)),
      CARE_MS,
    );
  };
  const [teaching, setTeaching] = useState(false);
  const [showWork, setShowWork] = useBotShowWork({
    environmentId: entry.environmentId,
    threadId: entry.bot.threadId,
  });
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(entry.environmentId));
  const canShareWithGuest = useAtomValue(canShareWithGuestAtom(entry.environmentId));
  const panelOpen = useAtomValue(botPanelOpenAtom);
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused);
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  const m = useMessages();
  const clearChat = useAtomCommand(serverEnvironment.clearBotChat);
  const canClearChat = useAtomValue(
    serverEnvironment.clearBotChat.permissionAtom(entry.environmentId),
  );
  const onClearChat = async () => {
    const message = gt`Clear ${{ name: entry.bot.name }}'s chat? The whole conversation is deleted and it starts fresh. Its settings, routines, files and memory stay.`;
    const confirmed =
      (await requestConfirmDialog(message, { variant: "destructive" })) ?? window.confirm(message);
    if (!confirmed) return;
    const result = await clearChat({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    });
    toastBotFailure(gt`Could not clear the chat`, result, m);
  };
  const statusLabel =
    status === "needs-you"
      ? gt({ context: "a bot's status" })`Needs you`
      : WORKING_STATES.has(status)
        ? gt({ context: "a bot's status" })`Working`
        : entry.bot.paused
          ? gt({ context: "a bot's status" })`Paused`
          : null;
  const pauseLabel = entry.bot.paused ? gt`Resume bot` : gt`Pause bot`;
  const panelLabel = panelOpen ? gt`Hide bot panel` : gt`Show bot panel`;
  const { terminalAvailable, terminalShortcutLabel, rightPanelAvailable, rightPanelShortcutLabel } =
    panelControls;
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <Menu>
        <MenuTrigger
          render={<button type="button" className="flex shrink-0 cursor-pointer" />}
          aria-label={entry.bot.name}
          onPointerEnter={() => setHovered(true)}
          onPointerLeave={() => setHovered(false)}
        >
          <BotPetAvatar
            key={cared?.key ?? 0}
            pet={pet}
            state={cared?.state ?? state}
            size={28}
            animate={hovered || opening || reacting || cared !== null}
            confetti={celebrating && cared === null}
          />
        </MenuTrigger>
        <MenuPopup align="start">
          <MenuItem onClick={() => care("feed")}>
            <BoneIcon />
            {gt({ context: "give a bot's pet a treat" })`Feed`}
          </MenuItem>
          <MenuItem onClick={() => care("pet")}>
            <HandHeartIcon />
            {gt({ context: "stroke a bot's pet" })`Pet`}
          </MenuItem>
        </MenuPopup>
      </Menu>
      <div className="flex min-w-0 items-baseline gap-2">
        <h2 className="min-w-0 truncate text-sm font-medium" dir={textDirection(entry.bot.name)}>
          {entry.bot.name}
        </h2>
        {statusLabel === null ? null : (
          <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">
            {statusLabel}
          </span>
        )}
        <BotPetJobLine
          environmentId={entry.environmentId}
          petId={entry.bot.pet}
          onOpenDetails={() => {
            if (!panelControls.threadPanelOpen) panelControls.onToggleThreadPanel();
          }}
        />
      </div>
      <div className="ms-auto flex shrink-0 items-center gap-0.5">
        <GuestShareIndicator threadRef={ref} />
        <SharedTooltipTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost-muted"
              disabled={!canOperate}
              aria-label={pauseLabel}
              onClick={() =>
                void setPaused({
                  environmentId: entry.environmentId,
                  input: { botId: entry.bot.id, paused: !entry.bot.paused },
                })
              }
            />
          }
          label={pauseLabel}
          side="bottom"
        >
          {entry.bot.paused ? <PlayIcon /> : <PauseIcon />}
        </SharedTooltipTrigger>
        <PanelLayoutControls
          {...panelControls}
          showTerminalControl={false}
          showRightPanelControl={false}
        />
        <SharedTooltipTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost-muted"
              aria-label={panelLabel}
              aria-pressed={panelOpen}
              onClick={() => appAtomRegistry.set(botPanelOpenAtom, !panelOpen)}
            />
          }
          label={panelLabel}
          side="bottom"
        >
          <PanelRightIcon />
        </SharedTooltipTrigger>
        <Menu>
          <SharedTooltipTrigger
            render={
              <MenuTrigger
                render={<Button size="icon-sm" variant="ghost-muted" aria-label={gt`More`} />}
              />
            }
            label={gt`More`}
            side="bottom"
          >
            <EllipsisIcon />
          </SharedTooltipTrigger>
          <MenuPopup align="end">
            <MenuItem disabled={!canTeach} onClick={() => setTeaching(true)}>
              <PawPrintIcon />
              {gt`Teach a motion`}
            </MenuItem>
            <MenuItem
              onClick={() =>
                openBotDialog({
                  kind: "settings",
                  environmentId: entry.environmentId,
                  botId: entry.bot.id,
                })
              }
            >
              <SettingsIcon />
              {gt`Bot settings`}
            </MenuItem>
            <MenuItem onClick={() => setShowWork(!showWork)}>
              {showWork ? <MessagesSquareIcon /> : <ListTreeIcon />}
              {showWork ? gt`Show chat` : gt`Show work`}
            </MenuItem>
            <MenuItem disabled={!canClearChat} onClick={() => void onClearChat()}>
              <EraserIcon />
              {gt`Clear chat`}
            </MenuItem>
            {window.desktopBridge?.setPetOverlay === undefined ? null : (
              <MenuItem onClick={() => void putBotOnDesktop(entry.environmentId, entry.bot.id)}>
                <MonitorIcon />
                {gt`Put on desktop`}
              </MenuItem>
            )}
            <MenuSeparator />
            <MenuItem disabled={!terminalAvailable} onClick={panelControls.onToggleTerminal}>
              <PanelBottomIcon />
              {gt`Toggle terminal drawer`}
              {terminalShortcutLabel ? <MenuShortcut>{terminalShortcutLabel}</MenuShortcut> : null}
            </MenuItem>
            <MenuItem disabled={!rightPanelAvailable} onClick={panelControls.onToggleRightPanel}>
              <PanelRightIcon />
              {gt`Toggle right panel`}
              {rightPanelShortcutLabel ? (
                <MenuShortcut>{rightPanelShortcutLabel}</MenuShortcut>
              ) : null}
            </MenuItem>
            {onFindInThread === undefined && !canShareWithGuest ? null : <MenuSeparator />}
            {onFindInThread === undefined ? null : (
              <MenuItem onClick={() => onFindInThread(ref)}>
                <TextSearchIcon />
                {gt`Find in thread`}
              </MenuItem>
            )}
            {canShareWithGuest ? (
              <MenuItem onClick={() => openGuestShareDialog(ref)}>
                <UserPlusIcon />
                {gt`Share with guest`}
              </MenuItem>
            ) : null}
          </MenuPopup>
        </Menu>
      </div>
      <TeachMotionDialog
        environmentId={entry.environmentId}
        petId={pet.id}
        open={teaching}
        onOpenChange={setTeaching}
      />
    </div>
  );
}

export function BotSidePanel({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  return (
    <aside
      aria-label={gt`Bot panel`}
      // Over the chat on a phone, beside it from the small breakpoint up.
      className="absolute inset-y-0 end-0 z-20 flex w-full flex-col overflow-y-auto border-s border-border/60 bg-background px-2 pb-2 sm:static sm:w-80 sm:shrink-0 sm:pt-2"
    >
      <div className="sticky top-0 z-10 -mx-2 mb-1 flex items-center justify-between border-b border-border/60 bg-background py-1.5 ps-4 pe-2 sm:hidden">
        <h2 className="text-sm font-medium">
          <T context="title of a bot's side panel">Details</T>
        </h2>
        <Button
          size="icon-sm"
          variant="ghost-muted"
          aria-label={gt`Close`}
          onClick={() => appAtomRegistry.set(botPanelOpenAtom, false)}
        >
          <XIcon />
        </Button>
      </div>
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
          timestamp={
            run.skipCount !== undefined && run.finishedAt !== null
              ? `${formatShortTimestamp(run.startedAt, timestampFormat)} - ${formatShortTimestamp(run.finishedAt, timestampFormat)}`
              : formatShortTimestamp(run.startedAt, timestampFormat)
          }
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
    reaction: gt({ context: "what started a bot's run" })`Your reaction`,
    brief: gt({ context: "what started a bot's run" })`Morning brief`,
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
    <li className="text-xs">
      <div className="flex items-baseline gap-1.5">
        <span className="font-medium">{outcome}</span>
        <span className="text-muted-foreground">
          {/* An action on a session is the bot's own doing; nothing woke it. */}
          {run.outcome === "acted"
            ? timestamp
            : `${asker?.bot.name ?? remoteAsker ?? trigger} · ${timestamp}`}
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
    const message = gt`Delete the routine "${{ title: task.title }}"?`;
    const confirmed =
      (await requestConfirmDialog(message, { variant: "destructive" })) ?? window.confirm(message);
    if (!confirmed) return;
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
