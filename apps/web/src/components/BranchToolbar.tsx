import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import { contextMenuSourceOf } from "../contextMenuSource";
import {
  ClipboardApiUnavailableError,
  ClipboardWriteError,
  writeTextToClipboard,
} from "../hooks/useCopyToClipboard";
import * as Schema from "effect/Schema";
import { formatFilePathForClipboard } from "@t3tools/client-runtime/media-actions";
import { readLocalApi } from "../localApi";
import { stackedThreadToast, toastManager } from "./ui/toast";
import { ComposerContextLabel } from "./ComposerContextLabel";
import { scopeProjectRef, scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentId, ProjectId, ThreadId } from "@t3tools/contracts";
import { msg, T, useGT, useMessages } from "gt-react";
import { m as resolveMessage } from "../i18n/messages";
import {
  FolderGit2Icon,
  FolderGitIcon,
  FolderIcon,
  GitBranchIcon,
  PlusIcon,
  ScaleIcon,
} from "~/lib/icons";
import {
  Fragment,
  type Ref,
  type MouseEvent as ReactMouseEvent,
  memo,
  useImperativeHandle,
  useRef,
  useState,
} from "react";

import { useAtomValue } from "@effect/atom-react";
import { useComposerDraftStore, type DraftId } from "../composerDraftStore";
import {
  handleHighlightedPinKeyDown,
  isPinnedSectionBoundary,
  useSetEnvironmentPinned,
} from "../hooks/useEnvironmentPin";
import { useOrderWhileOpen } from "../hooks/useOrderWhileOpen";
import { shortcutLabelForCommand } from "../keybindings";
import { primaryServerKeybindingsAtom } from "../state/server";
import { EnvironmentMachineIcon } from "./EnvironmentMachineIcon";
import { ProjectPinButton } from "./ProjectPinButton";
import { useProject, useThreadShellsForProjectRefs } from "../state/entities";
import {
  ADD_TO_MACHINE_LABEL_CLASS,
  type EnvMode,
  type EnvironmentOption,
  resolveCurrentWorkspaceLabel,
  resolveEnvModeLabel,
  resolveLockedWorkspaceLabel,
  resolvePreviousWorktreeLabel,
  resolvePreviousWorktreeSeed,
  shouldShowEnvironmentIndicator,
} from "./BranchToolbar.logic";
import {
  BranchToolbarBranchSelector,
  type BranchToolbarBranchSelectorHandle,
} from "./BranchToolbarBranchSelector";
import { openAddProjectToMachine } from "./AddProjectToMachineDialog";
import { type AddProjectTarget, useAddProjectTargets } from "../hooks/useAddProjectTargets";
import { PreviousWorktreeItemContent } from "./PreviousWorktreeItemContent";
import { WorktreeRepositoriesControl } from "./WorktreeRepositoriesControl";
import { useWorktreeBaseBranch } from "../worktreeRepositoryChoiceStore";
import { ThreadDetailsControl } from "./chat/ThreadDetailsControl";
import {
  THREAD_DETAILS_PANEL_ICON_CLASS,
  THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS,
} from "./chat/threadDetailsPanelStyles";
import { ComposerControl } from "./chat/ComposerControl";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuSub,
  MenuSubPopup,
  MenuSubTrigger,
  MenuTrigger,
} from "./ui/menu";
import { MiddleTruncate } from "./ui/middle-truncate";
import {
  ComposerPlacePicker,
  ComposerPlaceProjectColumn,
  ComposerPlaceSummary,
  ComposerPlaceText,
  filterPlaceRows,
  PlaceNote,
  type PlaceColumn,
  type PlaceColumnId,
  type PlaceRowData,
  PlaceRows,
  usePlacePicker,
} from "./chat/ComposerPlace";
import { closeOpenPopups } from "./ui/open-popups";
import { useComposerMenuProps } from "./chat/composerEventScope";
import { cn } from "~/lib/utils";
import { SharedTooltipTrigger } from "./ui/shared-tooltip";

const isClipboardApiUnavailableError = Schema.is(ClipboardApiUnavailableError);
const isClipboardWriteError = Schema.is(ClipboardWriteError);

export interface BranchToolbarHandle {
  openBranchPicker: () => void;
  /** Opens the new thread's place picker on a column. A started thread's place does not change. */
  openPlace: (column: PlaceColumnId) => void;
  toggleWorktreeMode: () => void;
  usePreviousWorktree: () => void;
}

interface BranchToolbarProps {
  layout?: "composer" | "panel";
  panelSection?: "all" | "workspace" | "branch";
  forceNewWorktree?: boolean;
  ref?: Ref<BranchToolbarHandle>;
  environmentId: EnvironmentId;
  threadId: ThreadId;
  projectId: ProjectId;
  worktreePath: string | null;
  isServerThread: boolean;
  /** Offers the workspace choice: the project folder is a repository or tracks one. */
  showGitControls: boolean;
  /** False when the project folder has no branch of its own to pick. Defaults to `showGitControls`. */
  showBranchControls?: boolean;
  draftId?: DraftId;
  onEnvModeChange: (mode: EnvMode) => void;
  envMode: EnvMode;
  activeThreadBranchOverride?: string | null;
  onActiveThreadBranchOverrideChange?: (branch: string | null) => void;
  startFromOrigin: boolean;
  onStartFromOriginChange: (startFromOrigin: boolean) => void;
  autoEnvironmentLabel?: string | undefined;
  onAutoEnvironment?: (() => void) | undefined;
  envLocked: boolean;
  onCheckoutPullRequestRequest?: (reference: string) => void;
  onComposerFocusRequest?: () => void;
  /** The thread's branch, for the new thread's place button. */
  branch?: string | null;
  availableEnvironments?: readonly EnvironmentOption[];
  onEnvironmentChange?: (environmentId: EnvironmentId) => void;
}

function showWorkspaceContextMenu(event: ReactMouseEvent, workspacePath: string) {
  const api = readLocalApi();
  if (!api) return;
  event.preventDefault();
  event.stopPropagation();
  void api.contextMenu
    .show(
      [{ id: "copy-path", label: resolveMessage(msg("Copy full path")), icon: "copy" }],
      { x: event.clientX, y: event.clientY },
      contextMenuSourceOf(event),
    )
    .then((action) => {
      if (action !== "copy-path") return;
      const clipboardPath = formatFilePathForClipboard(workspacePath);
      void writeTextToClipboard(clipboardPath, {
        target: "workspace path",
        unavailableMessage: msg("Clipboard API is unavailable while copying workspace path."),
        failureMessage: msg("Failed to copy workspace path to the clipboard."),
      }).then(undefined, (error: unknown) => {
        toastManager.add(
          stackedThreadToast({
            type: "error",
            title: resolveMessage(msg("Failed to copy path")),
            description: isClipboardApiUnavailableError(error)
              ? resolveMessage(msg("Clipboard API is unavailable while copying workspace path."))
              : isClipboardWriteError(error)
                ? resolveMessage(msg("Failed to copy workspace path to the clipboard."))
                : (thrownErrorMessage(error, resolveMessage) ??
                  resolveMessage(msg("An error occurred."))),
          }),
        );
      });
    });
}

interface RunContextSelectorProps {
  displayMode?: "toolbar" | "panel";
  workspaceRoot?: string;
  forceNewWorktree: boolean;
  /** False when the folder has no repository a worktree could come from. */
  offersWorkspaceModes: boolean;
  autoEnvironmentLabel?: string | undefined;
  onAutoEnvironment?: (() => void) | undefined;
  envLocked: boolean;
  envModeLocked: boolean;
  environmentId: EnvironmentId;
  availableEnvironments: readonly EnvironmentOption[] | undefined;
  showEnvironmentPicker: boolean;
  showEnvironmentIndicator: boolean;
  onEnvironmentChange: ((environmentId: EnvironmentId) => void) | undefined;
  effectiveEnvMode: EnvMode;
  activeWorktreePath: string | null;
  onEnvModeChange: (mode: EnvMode) => void;
  previousWorktreeLabel: string | null;
  previousWorktreeBranch: string | null;
  onUsePreviousWorktree: () => void;
  addTargets: readonly AddProjectTarget[];
  onAddToMachine: (environmentId: EnvironmentId) => void;
}

const RunContextSelector = memo(function RunContextSelector({
  displayMode = "toolbar",
  workspaceRoot,
  forceNewWorktree: requestedForceNewWorktree,
  offersWorkspaceModes,
  autoEnvironmentLabel,
  onAutoEnvironment,
  envLocked,
  envModeLocked,
  environmentId,
  availableEnvironments,
  showEnvironmentPicker,
  showEnvironmentIndicator,
  onEnvironmentChange,
  effectiveEnvMode: requestedEnvMode,
  activeWorktreePath,
  onEnvModeChange,
  previousWorktreeLabel,
  previousWorktreeBranch,
  onUsePreviousWorktree,
  addTargets,
  onAddToMachine,
}: RunContextSelectorProps) {
  const gt = useGT();
  const m = useMessages();
  const [menuOpen, setMenuOpen] = useState(false);
  const setEnvironmentPinned = useSetEnvironmentPinned();
  const keybindings = useAtomValue(primaryServerKeybindingsAtom);
  const pinShortcutLabel = shortcutLabelForCommand(keybindings, "thread.pin");
  const composerFloatingLayerProps = useComposerMenuProps();
  const orderedEnvironments = useOrderWhileOpen(
    availableEnvironments ?? [],
    (env) => env.environmentId,
    menuOpen,
  );
  const activeEnvironment =
    availableEnvironments?.find((env) => env.environmentId === environmentId) ?? null;
  // A folder no worktree can come from runs threads in place, whatever mode was requested.
  const forceNewWorktree = offersWorkspaceModes && requestedForceNewWorktree;
  const effectiveEnvMode = offersWorkspaceModes ? requestedEnvMode : "local";
  const WorkspaceIcon =
    effectiveEnvMode === "worktree"
      ? FolderGit2Icon
      : activeWorktreePath && offersWorkspaceModes
        ? FolderGitIcon
        : FolderIcon;
  const workspaceLabel = forceNewWorktree
    ? resolveEnvModeLabel("worktree", m)
    : envModeLocked
      ? resolveLockedWorkspaceLabel(activeWorktreePath, effectiveEnvMode, m)
      : effectiveEnvMode === "worktree"
        ? resolveEnvModeLabel("worktree", m)
        : resolveCurrentWorkspaceLabel(activeWorktreePath, m);
  const isPanel = displayMode === "panel";
  const workspaceModesLocked = envModeLocked || !offersWorkspaceModes;
  const isLocked = envLocked || (workspaceModesLocked && (!isPanel || !showEnvironmentPicker));
  const workspacePath =
    forceNewWorktree || (effectiveEnvMode === "worktree" && !activeWorktreePath)
      ? null
      : (activeWorktreePath ?? workspaceRoot);
  const handleContextMenu = (event: ReactMouseEvent) => {
    if (isPanel && workspacePath) {
      showWorkspaceContextMenu(event, workspacePath);
    }
  };
  const workspaceIcon = (
    <SharedTooltipTrigger
      render={<span className="inline-flex shrink-0" />}
      label={
        isPanel
          ? forceNewWorktree
            ? gt`Each model starts in its own worktree.`
            : (workspacePath ?? workspaceLabel)
          : workspaceLabel
      }
    >
      <WorkspaceIcon className={isPanel ? THREAD_DETAILS_PANEL_ICON_CLASS : "size-3 shrink-0"} />
    </SharedTooltipTrigger>
  );
  const environmentIcon = (
    <SharedTooltipTrigger
      render={<span className="inline-flex shrink-0" />}
      label={autoEnvironmentLabel ?? activeEnvironment?.label ?? gt`Run on`}
    >
      {autoEnvironmentLabel ? (
        <ScaleIcon
          className={isPanel ? THREAD_DETAILS_PANEL_ICON_CLASS : "size-3 shrink-0"}
          aria-hidden="true"
        />
      ) : (
        <EnvironmentMachineIcon
          kind={activeEnvironment?.machine ?? "server"}
          // Wide machine glyphs need a little more box to match the square row icons.
          className={
            isPanel ? cn(THREAD_DETAILS_PANEL_ICON_CLASS, "-mx-px size-4.5") : "size-3 shrink-0"
          }
        />
      )}
    </SharedTooltipTrigger>
  );
  const icon = showEnvironmentIndicator ? environmentIcon : workspaceIcon;
  const triggerContent = (
    <>
      {icon}
      <ComposerContextLabel displayMode={displayMode}>
        {autoEnvironmentLabel ??
          (showEnvironmentIndicator ? (activeEnvironment?.label ?? gt`Run on`) : workspaceLabel)}
      </ComposerContextLabel>
      {/* Trailing in the panel, so every row label starts on the same edge. */}
      {isPanel && showEnvironmentIndicator ? workspaceIcon : null}
    </>
  );

  if (isLocked) {
    return (
      <span
        className={cn(
          "inline-flex h-7 min-w-0 max-w-[48%] flex-initial items-center justify-start gap-1 rounded-md border border-transparent px-1.75 font-normal text-foreground/70 text-sm sm:h-6 sm:text-xs dark:text-muted-foreground",
          isPanel && "max-w-full",
          isPanel && THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS,
        )}
        onContextMenu={handleContextMenu}
        aria-label={
          isPanel
            ? gt`Run context: ${{
                context: [autoEnvironmentLabel ?? activeEnvironment?.label, workspaceLabel]
                  .filter(Boolean)
                  .join(", "),
              }}`
            : undefined
        }
        data-composer-context-control
      >
        {triggerContent}
      </span>
    );
  }

  return (
    <Menu open={menuOpen} onOpenChange={setMenuOpen}>
      <MenuTrigger
        render={isPanel ? <ThreadDetailsControl part="select" /> : <ComposerControl size="xs" />}
        className={isPanel ? undefined : "min-w-0 max-w-[48%] flex-initial justify-start"}
        onContextMenu={handleContextMenu}
        onMouseDownCapture={
          isPanel
            ? (event) => {
                if (event.button !== 0 || event.ctrlKey) event.stopPropagation();
              }
            : undefined
        }
        aria-label={
          isPanel
            ? gt`Run context: ${{
                context: [autoEnvironmentLabel ?? activeEnvironment?.label, workspaceLabel]
                  .filter(Boolean)
                  .join(", "),
              }}`
            : undefined
        }
        data-composer-context-control
        data-composer-shortcut={[
          showEnvironmentPicker && !envLocked ? "composer.host" : "",
          !workspaceModesLocked ? "composer.workspace" : "",
        ].join(" ")}
      >
        {triggerContent}
      </MenuTrigger>
      <MenuPopup
        align="start"
        side={isPanel ? "bottom" : "top"}
        className={
          isPanel
            ? "w-(--anchor-width)"
            : previousWorktreeLabel
              ? "w-[min(21rem,calc(100vw-2rem))]"
              : undefined
        }
        onKeyDown={(event) =>
          handleHighlightedPinKeyDown(
            event,
            keybindings,
            orderedEnvironments,
            (env) => env.environmentId,
            (env) => setEnvironmentPinned(env.environmentId, !env.pinned),
          )
        }
        {...(!isPanel ? composerFloatingLayerProps : {})}
      >
        {availableEnvironments &&
        ((showEnvironmentPicker && onEnvironmentChange) || addTargets.length > 0) ? (
          <>
            <MenuGroup>
              <MenuGroupLabel>
                <T>Run on</T>
              </MenuGroupLabel>
              <MenuRadioGroup
                value={autoEnvironmentLabel ? "auto" : environmentId}
                onValueChange={(value) =>
                  value === "auto"
                    ? onAutoEnvironment?.()
                    : onEnvironmentChange?.(value as EnvironmentId)
                }
              >
                {onAutoEnvironment && (
                  <MenuRadioItem
                    value="auto"
                    disabled={envLocked}
                    closeOnClick
                    onClick={() => {
                      if (autoEnvironmentLabel) onAutoEnvironment?.();
                    }}
                  >
                    <span className="flex min-w-0 items-center gap-1.5">
                      <ScaleIcon className="size-3" aria-hidden="true" />
                      <span className="min-w-0 truncate">
                        {autoEnvironmentLabel ?? gt`Auto balance`}
                      </span>
                    </span>
                  </MenuRadioItem>
                )}
                {orderedEnvironments.map((env, index) => {
                  const showPinnedBreak = isPinnedSectionBoundary(
                    orderedEnvironments,
                    index,
                    (candidate) => candidate.pinned === true,
                  );
                  return (
                    <Fragment key={env.environmentId}>
                      {showPinnedBreak ? <MenuSeparator /> : null}
                      <MenuRadioItem
                        data-pin-item-id={env.environmentId}
                        disabled={
                          envLocked || (!onEnvironmentChange && env.environmentId !== environmentId)
                        }
                        value={env.environmentId}
                        closeOnClick
                      >
                        <span className="flex w-full min-w-0 items-center gap-1.5">
                          <EnvironmentMachineIcon kind={env.machine} className="size-3 shrink-0" />
                          <span className="min-w-0 flex-1 truncate">{env.label}</span>
                          <ProjectPinButton
                            name={env.label}
                            pinned={env.pinned === true}
                            shortcutLabel={pinShortcutLabel}
                            onToggle={() => setEnvironmentPinned(env.environmentId, !env.pinned)}
                          />
                        </span>
                      </MenuRadioItem>
                    </Fragment>
                  );
                })}
              </MenuRadioGroup>
              {addTargets.length > 0 ? (
                <MenuSub>
                  <MenuSubTrigger>
                    <span className={ADD_TO_MACHINE_LABEL_CLASS}>
                      <PlusIcon className="size-3" />
                      <span className="min-w-0 truncate">
                        <T>Add to another machine</T>
                      </span>
                    </span>
                  </MenuSubTrigger>
                  <MenuSubPopup {...(!isPanel ? composerFloatingLayerProps : {})}>
                    {addTargets.map((target) => (
                      <MenuItem
                        key={target.environmentId}
                        onClick={() => onAddToMachine(target.environmentId)}
                      >
                        <span className="flex min-w-0 items-center gap-1.5">
                          <EnvironmentMachineIcon kind={target.machine} className="size-3" />
                          <span className="min-w-0 truncate">{target.label}</span>
                        </span>
                      </MenuItem>
                    ))}
                  </MenuSubPopup>
                </MenuSub>
              ) : null}
            </MenuGroup>
            {offersWorkspaceModes ? <MenuSeparator /> : null}
          </>
        ) : null}
        {offersWorkspaceModes ? (
          <MenuGroup>
            <MenuGroupLabel>
              <T>Workspace</T>
            </MenuGroupLabel>
            <MenuRadioGroup
              value={effectiveEnvMode}
              onValueChange={(value) => {
                if (value === "previous-worktree") {
                  onUsePreviousWorktree();
                  return;
                }
                onEnvModeChange(value as EnvMode);
              }}
            >
              <MenuRadioItem
                disabled={envModeLocked || forceNewWorktree}
                value="local"
                closeOnClick
              >
                <span className="flex min-w-0 items-center gap-1.5">
                  {activeWorktreePath ? (
                    <FolderGitIcon className="size-3" />
                  ) : (
                    <FolderIcon className="size-3" />
                  )}
                  <MiddleTruncate value={resolveCurrentWorkspaceLabel(activeWorktreePath, m)} />
                </span>
              </MenuRadioItem>
              <MenuRadioItem disabled={envModeLocked} value="worktree" closeOnClick>
                <span className="flex min-w-0 items-center gap-1.5">
                  <FolderGit2Icon className="size-3" />
                  <span className="min-w-0 truncate">{resolveEnvModeLabel("worktree", m)}</span>
                </span>
              </MenuRadioItem>
              {previousWorktreeLabel ? (
                <MenuRadioItem disabled={envModeLocked} value="previous-worktree" closeOnClick>
                  <PreviousWorktreeItemContent branch={previousWorktreeBranch} />
                </MenuRadioItem>
              ) : null}
            </MenuRadioGroup>
          </MenuGroup>
        ) : null}
      </MenuPopup>
    </Menu>
  );
});

export const BranchToolbar = memo(function BranchToolbar({
  layout = "composer",
  panelSection = "all",
  forceNewWorktree = false,
  ref,
  environmentId,
  threadId,
  projectId,
  worktreePath,
  isServerThread,
  showGitControls,
  showBranchControls = showGitControls,
  draftId,
  onEnvModeChange,
  envMode,
  activeThreadBranchOverride,
  onActiveThreadBranchOverrideChange,
  startFromOrigin,
  onStartFromOriginChange,
  autoEnvironmentLabel,
  onAutoEnvironment,
  envLocked,
  onCheckoutPullRequestRequest,
  onComposerFocusRequest,
  availableEnvironments,
  onEnvironmentChange,
  branch = null,
}: BranchToolbarProps) {
  const gt = useGT();
  const m = useMessages();
  const keybindings = useAtomValue(primaryServerKeybindingsAtom);
  const picker = usePlacePicker();
  const [branchColumn, setBranchColumn] = useState<HTMLElement | null>(null);
  const branchSelectorRef = useRef<BranchToolbarBranchSelectorHandle>(null);
  const threadRef = scopeThreadRef(environmentId, threadId);
  const setDraftThreadContext = useComposerDraftStore((store) => store.setDraftThreadContext);
  // The composer retains resolved thread details while bootstrap cleanup can remove its shell.
  const activeProjectRef = scopeProjectRef(environmentId, projectId);
  const activeProject = useProject(activeProjectRef);
  const activeWorktreePath = forceNewWorktree ? null : worktreePath;
  const effectiveEnvMode = forceNewWorktree ? "worktree" : envMode;
  const envModeLocked = envLocked || (isServerThread && activeWorktreePath !== null);

  const canUsePreviousWorktree = !isServerThread && !envModeLocked && !forceNewWorktree;
  const projectRefsForWorktreeLookup = canUsePreviousWorktree ? [activeProjectRef] : [];
  const projectThreads = useThreadShellsForProjectRefs(projectRefsForWorktreeLookup);
  const previousWorktreeSeed = canUsePreviousWorktree
    ? resolvePreviousWorktreeSeed({
        threads: projectThreads,
        currentWorktreePath: activeWorktreePath,
      })
    : null;
  const previousWorktreeLabel = previousWorktreeSeed
    ? resolvePreviousWorktreeLabel(previousWorktreeSeed, m)
    : null;
  const onUsePreviousWorktree = () => {
    if (!previousWorktreeSeed) return;
    setDraftThreadContext(draftId ?? threadRef, {
      branch: previousWorktreeSeed.branch,
      worktreePath: previousWorktreeSeed.worktreePath,
      envMode: "worktree",
      projectRef: activeProjectRef,
    });
  };

  // A new thread, or a started one that has sent nothing and holds no worktree, can still move.
  const placeEditable =
    layout === "composer" &&
    (!isServerThread || (onActiveThreadBranchOverrideChange !== undefined && !envLocked));
  const openPlace = (column: PlaceColumnId) => {
    if (!placeEditable) return;
    if (picker.state.column === null) closeOpenPopups();
    // Brings the refs up to date for the Branch column.
    branchSelectorRef.current?.open();
    picker.openAt(column);
  };

  useImperativeHandle(
    ref,
    () => ({
      openBranchPicker: () =>
        placeEditable && showGitControls ? openPlace("branch") : branchSelectorRef.current?.open(),
      openPlace,
      // Same gates as the Workspace menu's radios: a started worktree or a forced one is fixed.
      toggleWorktreeMode: () => {
        if (!showGitControls || envModeLocked || forceNewWorktree) return;
        onEnvModeChange(effectiveEnvMode === "worktree" ? "local" : "worktree");
      },
      usePreviousWorktree: () => {
        if (!showGitControls || !canUsePreviousWorktree || !previousWorktreeSeed) return;
        onUsePreviousWorktree();
        onComposerFocusRequest?.();
      },
    }),
    [
      openPlace,
      placeEditable,
      canUsePreviousWorktree,
      effectiveEnvMode,
      envModeLocked,
      forceNewWorktree,
      onEnvModeChange,
      onComposerFocusRequest,
      onUsePreviousWorktree,
      previousWorktreeSeed,
      showGitControls,
    ],
  );

  const addTargets = useAddProjectTargets(activeProject, availableEnvironments);
  const onAddToMachine = (targetEnvironmentId: EnvironmentId | null) =>
    openAddProjectToMachine({ projectRef: activeProjectRef, targetEnvironmentId });
  // A project on one machine still gets the picker when it can be added to another.
  const hasMultipleEnvironments = (availableEnvironments?.length ?? 0) > 1 || addTargets.length > 0;
  const showEnvironmentPicker = hasMultipleEnvironments && onEnvironmentChange !== undefined;
  const activeEnvironmentOption =
    availableEnvironments?.find((env) => env.environmentId === environmentId) ?? null;
  // Started threads get no handler but still show which machine they run on,
  // matching the strip visibility ChatView computes from the same inputs.
  const showEnvironmentIndicator = shouldShowEnvironmentIndicator({
    activeEnvironment: activeEnvironmentOption,
    canPickEnvironment: hasMultipleEnvironments,
  });
  const plainProjectBaseBranch = useWorktreeBaseBranch(activeProject ?? null);

  if (!activeProject) return null;

  const startsNewWorktree =
    showGitControls && effectiveEnvMode === "worktree" && activeWorktreePath === null;
  const offersRepositoryChoice =
    startsNewWorktree &&
    !isServerThread &&
    !envModeLocked &&
    (activeProject.trackedFolders?.length ?? 0) > 0;

  if (layout === "panel") {
    return (
      <div className="flex w-full flex-col" data-thread-panel-run-context>
        {panelSection !== "branch" ? (
          <RunContextSelector
            displayMode="panel"
            workspaceRoot={activeProject.workspaceRoot}
            forceNewWorktree={forceNewWorktree}
            offersWorkspaceModes={showGitControls}
            autoEnvironmentLabel={autoEnvironmentLabel}
            onAutoEnvironment={onAutoEnvironment}
            envLocked={envLocked}
            envModeLocked={envModeLocked}
            environmentId={environmentId}
            availableEnvironments={availableEnvironments}
            showEnvironmentPicker={showEnvironmentPicker}
            showEnvironmentIndicator={activeEnvironmentOption !== null}
            onEnvironmentChange={onEnvironmentChange}
            effectiveEnvMode={effectiveEnvMode}
            activeWorktreePath={activeWorktreePath}
            onEnvModeChange={onEnvModeChange}
            previousWorktreeLabel={previousWorktreeLabel}
            previousWorktreeBranch={previousWorktreeSeed?.branch ?? null}
            onUsePreviousWorktree={onUsePreviousWorktree}
            addTargets={addTargets}
            onAddToMachine={onAddToMachine}
          />
        ) : null}
        {panelSection !== "workspace" ? (
          <BranchToolbarBranchSelector
            displayMode="panel"
            forceNewWorktree={forceNewWorktree}
            className="w-full"
            environmentId={environmentId}
            threadId={threadId}
            {...(draftId ? { draftId } : {})}
            envLocked={envLocked}
            effectiveEnvModeOverride={effectiveEnvMode}
            {...(activeThreadBranchOverride !== undefined ? { activeThreadBranchOverride } : {})}
            {...(onActiveThreadBranchOverrideChange ? { onActiveThreadBranchOverrideChange } : {})}
            startFromOrigin={startFromOrigin}
            onStartFromOriginChange={onStartFromOriginChange}
            {...(onCheckoutPullRequestRequest ? { onCheckoutPullRequestRequest } : {})}
            {...(onComposerFocusRequest ? { onComposerFocusRequest } : {})}
          />
        ) : null}
      </div>
    );
  }

  const machineLabel = autoEnvironmentLabel ?? activeEnvironmentOption?.label ?? null;
  const machine =
    showEnvironmentIndicator && machineLabel ? (
      <span className="flex min-w-0 items-center gap-1.5">
        {autoEnvironmentLabel ? (
          <ScaleIcon className="size-3.5 shrink-0 opacity-70" />
        ) : (
          <EnvironmentMachineIcon
            kind={activeEnvironmentOption?.machine ?? "server"}
            className="size-3.5 shrink-0 opacity-70"
          />
        )}
        <span className="min-w-0 max-w-40 truncate">{machineLabel}</span>
      </span>
    ) : null;
  const branchSelector = showBranchControls ? (
    <BranchToolbarBranchSelector
      forceNewWorktree={forceNewWorktree}
      ref={branchSelectorRef}
      displayMode="place"
      environmentId={environmentId}
      threadId={threadId}
      {...(draftId ? { draftId } : {})}
      envLocked={envLocked}
      effectiveEnvModeOverride={effectiveEnvMode}
      {...(activeThreadBranchOverride !== undefined ? { activeThreadBranchOverride } : {})}
      {...(onActiveThreadBranchOverrideChange ? { onActiveThreadBranchOverrideChange } : {})}
      startFromOrigin={startFromOrigin}
      onStartFromOriginChange={onStartFromOriginChange}
      {...(onCheckoutPullRequestRequest ? { onCheckoutPullRequestRequest } : {})}
      {...(onComposerFocusRequest ? { onComposerFocusRequest } : {})}
    />
  ) : null;

  if (!placeEditable) {
    const workspacePath = activeWorktreePath ?? activeProject.workspaceRoot;
    return (
      <ComposerPlaceText onContextMenu={(event) => showWorkspaceContextMenu(event, workspacePath)}>
        <ComposerPlaceSummary
          project={activeProject.title}
          branch={branchSelector}
          machine={machine}
        />
      </ComposerPlaceText>
    );
  }

  const workspaceRows: PlaceRowData[] = showGitControls
    ? [
        {
          key: "worktree",
          label: resolveEnvModeLabel("worktree", m),
          icon: <FolderGit2Icon className="size-4 text-muted-foreground" />,
          selected: effectiveEnvMode === "worktree",
          disabled: envModeLocked,
          onPick: () => onEnvModeChange("worktree"),
        },
        {
          key: "local",
          label: resolveCurrentWorkspaceLabel(activeWorktreePath, m),
          icon: activeWorktreePath ? (
            <FolderGitIcon className="size-4 text-muted-foreground" />
          ) : (
            <FolderIcon className="size-4 text-muted-foreground" />
          ),
          selected: effectiveEnvMode === "local",
          disabled: envModeLocked || forceNewWorktree,
          onPick: () => onEnvModeChange("local"),
        },
        ...(previousWorktreeLabel
          ? [
              {
                key: "previous-worktree",
                label: previousWorktreeLabel,
                icon: <FolderGitIcon className="size-4 text-muted-foreground" />,
                note: previousWorktreeSeed?.branch,
                disabled: envModeLocked,
                onPick: () => {
                  onUsePreviousWorktree();
                  picker.close();
                  onComposerFocusRequest?.();
                },
              },
            ]
          : []),
      ]
    : [];
  const pickMachine = (pick: () => void) => () => {
    pick();
    picker.close();
    onComposerFocusRequest?.();
  };
  const machineRows: PlaceRowData[] =
    showEnvironmentPicker || addTargets.length > 0
      ? [
          ...(onAutoEnvironment
            ? [
                {
                  key: "auto",
                  label: autoEnvironmentLabel ?? gt`Auto balance`,
                  icon: <ScaleIcon className="size-4 text-muted-foreground" />,
                  selected: autoEnvironmentLabel !== undefined,
                  disabled: envLocked,
                  onPick: pickMachine(onAutoEnvironment),
                },
              ]
            : []),
          ...(availableEnvironments ?? []).map((env) => ({
            key: env.environmentId,
            label: env.label,
            icon: <EnvironmentMachineIcon kind={env.machine} className="size-4 opacity-70" />,
            selected: autoEnvironmentLabel === undefined && env.environmentId === environmentId,
            disabled: envLocked || (!onEnvironmentChange && env.environmentId !== environmentId),
            onPick: pickMachine(() => {
              if (env.environmentId !== environmentId) onEnvironmentChange?.(env.environmentId);
            }),
          })),
          ...(addTargets.length > 0
            ? [
                {
                  key: "add-to-machine",
                  label: gt`Add to another machine`,
                  icon: <PlusIcon className="size-4 text-muted-foreground" />,
                  onPick: pickMachine(() => onAddToMachine(null)),
                },
              ]
            : []),
        ]
      : [];

  const { state } = picker;
  const activeIn = (column: PlaceColumnId) => (state.column === column ? state.index : undefined);
  const queryIn = (column: PlaceColumnId) => (state.column === column ? state.query : "");
  const shownWorkspaceRows = filterPlaceRows(workspaceRows, queryIn("branch")).length;
  const branchActive = activeIn("branch");
  const columns: PlaceColumn[] = [
    ...(draftId && !isServerThread
      ? [
          {
            id: "project" as const,
            label: gt({ context: "column header, the project a new thread works in" })`Project`,
            shortcutLabel: shortcutLabelForCommand(keybindings, "composer.workspace"),
            content:
              state.column === null ? null : (
                <ComposerPlaceProjectColumn
                  draftId={draftId}
                  activeProjectRef={activeProjectRef}
                  query={queryIn("project")}
                  active={activeIn("project")}
                  onPicked={() => {
                    picker.close();
                    onComposerFocusRequest?.();
                  }}
                />
              ),
          },
        ]
      : []),
    ...(showGitControls
      ? [
          {
            id: "branch" as const,
            label: gt({ context: "column header, the git branch a new thread works on" })`Branch`,
            shortcutLabel: shortcutLabelForCommand(keybindings, "composer.branch"),
            content: (
              <>
                <PlaceRows rows={workspaceRows} query={queryIn("branch")} active={branchActive} />
                {showBranchControls ? (
                  <div ref={setBranchColumn} className="contents" />
                ) : startsNewWorktree ? (
                  <PlaceNote>
                    {plainProjectBaseBranch === ""
                      ? m(msg("Each repository starts from its own default branch"))
                      : m(
                          msg`Repositories start from ${{ branch: plainProjectBaseBranch }} where they have it`,
                        )}
                  </PlaceNote>
                ) : null}
              </>
            ),
          },
        ]
      : []),
    ...(machineRows.length > 0
      ? [
          {
            id: "machine" as const,
            label: gt({ context: "column header, the computer a new thread runs on" })`Machine`,
            shortcutLabel: shortcutLabelForCommand(keybindings, "composer.host"),
            content: (
              <PlaceRows
                rows={machineRows}
                query={queryIn("machine")}
                active={activeIn("machine")}
              />
            ),
          },
        ]
      : []),
  ];
  const branchSummary = startsNewWorktree
    ? gt({ context: "where a new thread runs: a worktree created for it" })`new worktree`
    : (activeThreadBranchOverride ?? branch ?? resolveCurrentWorkspaceLabel(activeWorktreePath, m));

  return (
    <div className="flex min-w-0 items-center gap-1" data-composer-place-root="">
      <ComposerPlacePicker
        picker={{ ...picker, openAt: openPlace }}
        columns={columns}
        label={gt`Where the thread runs`}
      >
        <ComposerPlaceSummary
          project={activeProject.title}
          branch={
            showGitControls ? (
              <span className="flex min-w-0 items-center gap-1.5">
                <GitBranchIcon className="size-3.5 shrink-0 opacity-70" />
                <span className="min-w-0 max-w-40 truncate">{branchSummary}</span>
              </span>
            ) : null
          }
          machine={machine}
        />
      </ComposerPlacePicker>
      {offersRepositoryChoice ? (
        <WorktreeRepositoriesControl
          project={activeProject}
          draftTarget={draftId ?? threadRef}
          offersBaseBranch={!showBranchControls}
        />
      ) : null}
      {showBranchControls ? (
        <BranchToolbarBranchSelector
          forceNewWorktree={forceNewWorktree}
          ref={branchSelectorRef}
          column={{
            container: state.column === null ? null : branchColumn,
            query: queryIn("branch"),
            active:
              branchActive === undefined || branchActive === null
                ? undefined
                : branchActive - shownWorkspaceRows,
            onClose: () => {
              picker.close();
            },
          }}
          environmentId={environmentId}
          threadId={threadId}
          {...(draftId ? { draftId } : {})}
          envLocked={envLocked}
          effectiveEnvModeOverride={effectiveEnvMode}
          {...(activeThreadBranchOverride !== undefined ? { activeThreadBranchOverride } : {})}
          {...(onActiveThreadBranchOverrideChange ? { onActiveThreadBranchOverrideChange } : {})}
          startFromOrigin={startFromOrigin}
          onStartFromOriginChange={onStartFromOriginChange}
          {...(onCheckoutPullRequestRequest ? { onCheckoutPullRequestRequest } : {})}
          {...(onComposerFocusRequest ? { onComposerFocusRequest } : {})}
        />
      ) : null}
    </div>
  );
});
