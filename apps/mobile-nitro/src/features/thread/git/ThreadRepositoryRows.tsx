import { useAtomValue } from "@effect/atom-react";
import { formatDiffCount } from "@t3tools/client-runtime/diff-count";
import { isAtomCommandInterrupted, runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  addableTaskFolderRepositories,
  pinnableThreadRepositories,
  repositorySectionSummary,
  THREAD_REPOSITORY_SECTIONS_VISIBLE,
  threadChangedRepositories,
  threadRepositorySections,
  type PinnedThreadRepository,
  type RepositorySectionSummary,
  type ThreadRepositorySection,
  type ThreadRepositorySections,
} from "@t3tools/client-runtime/state/thread-repositories";
import { AuthFilesystemReadScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { TaskFolder } from "@t3tools/contracts/workspaceFolders";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { msg, plural, part } from "gt-i18n";
import { memo, useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { type MessageResolver, useMessages } from "../../../i18n/messages.ts";
import { filesystemEnvironment } from "../../../state/filesystem.ts";
import { commandError, formatQueryError } from "../../../state/forge.ts";
import { appAtomRegistry } from "../../../state/registry.ts";
import { useEnvironmentScope } from "../../../state/server.ts";
import { environmentThreadDetails } from "../../../state/threads.ts";
import { vcsEnvironment } from "../../../state/vcs.ts";
import { GroupedRow, GroupedSection } from "../../../ui/Grouped.tsx";
import { useTheme } from "../../../ui/theme.ts";
import { showAlert } from "../../../ui/uikit.ts";
import { pinRepositoryToThread, useThreadRepositoryPins } from "./threadRepositoryPins.ts";

function repositoryRowDescription(
  summary: RepositorySectionSummary | null,
  error: string | null,
  resolve: MessageResolver,
): string {
  if (summary === null) return error ?? resolve(msg("Checking status"));
  if (!summary.isRepository) return resolve(msg("Not a Git repository"));
  const branch = summary.branch ?? resolve(msg("Detached HEAD"));
  if (summary.changedFiles === 0) return resolve(msg`${{ branch }} · Clean`);
  return resolve(
    msg`${{ branch }} · ${plural(
      { count: summary.changedFiles },
      {
        one: part`${{ count: summary.changedFiles }} file`,
        other: part`${{ count: summary.changedFiles }} files`,
      },
    )} · +${{ insertions: formatDiffCount(summary.insertions) }} −${{ deletions: formatDiffCount(summary.deletions) }}`,
  );
}

function Footnote(props: { readonly text: string }) {
  const theme = useTheme();
  return (
    <View layout={{ paddingLeft: 18, paddingRight: 18, paddingTop: 14, paddingBottom: 14 }}>
      <Text fontSize={14} color={theme.secondary} numberOfLines={0}>
        {props.text}
      </Text>
    </View>
  );
}

const RepositoryRow = memo(function RepositoryRow(props: {
  readonly environmentId: EnvironmentId;
  readonly section: ThreadRepositorySection;
  readonly onOpen: (section: ThreadRepositorySection) => void;
}) {
  const m = useMessages();
  // Local status only: a remote read for every listed repository would fetch on a timer. The
  // repository opened for actions holds the full subscription, and its remote updates land here.
  const status = useAtomValue(
    vcsEnvironment.status({
      environmentId: props.environmentId,
      input: { cwd: props.section.cwd, includeRemote: false },
    }),
  );
  const summary = repositorySectionSummary(AsyncResult.getOrElse(status, () => null));
  const error = status._tag === "Failure" ? formatQueryError(status.cause, m) : null;
  return (
    <GroupedRow
      icon="folder"
      title={props.section.name}
      subtitle={repositoryRowDescription(summary, error, m)}
      {...(summary?.isRepository && summary.pullRequest
        ? { detail: `#${summary.pullRequest.number}` }
        : {})}
      chevron
      onPress={() => props.onOpen(props.section)}
    />
  );
});

/** Mounted while the picker is open, so the folder list is read only when someone asks for it. */
function OtherRepositoryRows(props: {
  readonly environmentId: EnvironmentId;
  readonly projectId: ProjectId;
  readonly threadCwd: string | null;
  readonly taskFolder: TaskFolder | null;
  readonly sections: ThreadRepositorySections;
  readonly onPick: (repository: PinnedThreadRepository) => void;
}) {
  const m = useMessages();
  const folders = useAtomValue(
    filesystemEnvironment.listFolders({
      environmentId: props.environmentId,
      input: { projectId: props.projectId },
    }),
  );
  const data = AsyncResult.getOrElse(folders, () => null);
  if (data === null) {
    return (
      <Footnote
        text={
          folders._tag === "Failure"
            ? formatQueryError(folders.cause, m)
            : m(msg("Loading repositories…"))
        }
      />
    );
  }
  const repositories =
    props.taskFolder === null
      ? pinnableThreadRepositories({
          folders: data.folders,
          sections: props.sections,
          threadCwd: props.threadCwd,
        })
      : addableTaskFolderRepositories({ folders: data.folders, taskFolder: props.taskFolder });
  if (repositories.length === 0) return <Footnote text={m(msg("No other repositories"))} />;
  return repositories.map((repository) => (
    <GroupedRow
      key={repository.repositoryPath}
      icon="plus"
      title={repository.name}
      onPress={() => props.onPick(repository)}
    />
  ));
}

/**
 * apps/mobile's ThreadRepositoryRows: the tracked repositories a thread changed or the user added,
 * or the worktrees in its task folder. Folded rows are not rendered, so they hold no subscription.
 */
export function ThreadRepositoryRows(props: {
  readonly threadRef: ScopedThreadRef;
  readonly projectId: ProjectId;
  /** The thread's own folder, which has its own Git controls when it is a repository. */
  readonly threadCwd: string | null;
  /**
   * The thread's task folder. Its repositories are then the only ones listed, each bound to the
   * thread's own worktree of it, and adding one creates that worktree.
   */
  readonly taskFolder: TaskFolder | null;
  /** False when the thread reaches no tracked repository: it lists only what it changed. */
  readonly reachesTracked: boolean;
  readonly onTaskFolderChange: () => void;
  /** Says so when no repository is listed, instead of leaving the section blank. */
  readonly explainsEmpty: boolean;
  readonly onOpen: (section: ThreadRepositorySection) => void;
}) {
  const { threadRef, taskFolder } = props;
  const m = useMessages();
  // Only what the rows read, so streamed messages do not re-render them.
  const threadAtom = environmentThreadDetails.threadAtom(threadRef);
  const checkpoints = useAtomValue(threadAtom, (thread) => thread?.projection.checkpoints);
  const checkpointScopes = useAtomValue(
    threadAtom,
    (thread) => thread?.projection.checkpointScopes,
  );
  const pinned = useThreadRepositoryPins(threadRef);
  const canReadFiles = useEnvironmentScope(threadRef.environmentId, AuthFilesystemReadScope);
  const canAddWorktree = useAtomValue(
    filesystemEnvironment.addTaskFolderRepository.permissionAtom(threadRef.environmentId),
  );
  const [showAll, setShowAll] = useState(false);
  const [isPickerOpen, setIsPickerOpen] = useState(false);
  const [addingName, setAddingName] = useState<string | null>(null);

  const sections = threadRepositorySections({
    changed:
      checkpoints === undefined || checkpointScopes === undefined
        ? []
        : threadChangedRepositories({ checkpoints, checkpointScopes }),
    pinned,
    threadCwd: props.threadCwd,
    showAll,
    taskFolder,
    reachesTracked: props.reachesTracked,
  });
  const addWorktree = async (repository: PinnedThreadRepository) => {
    if (addingName !== null) return;
    setAddingName(repository.name);
    setIsPickerOpen(false);
    const result = await runAtomCommand(
      appAtomRegistry,
      filesystemEnvironment.addTaskFolderRepository,
      {
        environmentId: threadRef.environmentId,
        input: { threadId: threadRef.threadId, repositoryPath: repository.repositoryPath },
      },
      { reportFailure: false },
    );
    setAddingName(null);
    if (result._tag === "Failure") {
      if (isAtomCommandInterrupted(result)) return;
      void showAlert(
        m(msg`Could not add ${{ name: repository.name }}`),
        commandError(result, m) ?? "",
      );
      return;
    }
    props.onTaskFolderChange();
    setShowAll(true);
  };
  const offersPicker =
    props.reachesTracked && canReadFiles && (taskFolder === null || canAddWorktree);
  const explainsEmpty =
    sections.visible.length === 0 && props.explainsEmpty && props.reachesTracked;
  if (sections.visible.length === 0 && !explainsEmpty && !offersPicker) return null;
  const foldable =
    sections.hidden.length > 0 ||
    (showAll && sections.visible.length > THREAD_REPOSITORY_SECTIONS_VISIBLE);
  const pickerSubtitle =
    isPickerOpen || addingName !== null
      ? null
      : taskFolder === null
        ? m(msg("Add a tracked repository to this thread"))
        : m(msg("Add a worktree of a tracked repository"));

  return (
    <GroupedSection title={m(msg("Repositories"))}>
      {explainsEmpty ? (
        <Footnote
          key="empty"
          text={
            taskFolder === null
              ? m(msg("Repositories appear here once this thread changes them."))
              : m(msg("This thread has no repository worktrees yet."))
          }
        />
      ) : null}
      {sections.visible.map((section) => (
        <RepositoryRow
          key={section.key}
          environmentId={threadRef.environmentId}
          section={section}
          onOpen={props.onOpen}
        />
      ))}
      {foldable ? (
        <GroupedRow
          key="fold"
          icon={showAll ? "chevron.up" : "chevron.down"}
          title={
            showAll ? m(msg("Show fewer")) : m(msg`Show ${{ count: sections.hidden.length }} more`)
          }
          onPress={() => setShowAll((current) => !current)}
        />
      ) : null}
      {offersPicker ? (
        <GroupedRow
          key="picker"
          icon="folder.badge.plus"
          title={
            addingName === null
              ? m(msg("Other repositories…"))
              : m(msg`Adding a worktree of ${{ name: addingName }}…`)
          }
          {...(pickerSubtitle === null ? {} : { subtitle: pickerSubtitle })}
          disabled={addingName !== null}
          onPress={() => setIsPickerOpen((current) => !current)}
        />
      ) : null}
      {offersPicker && isPickerOpen ? (
        <OtherRepositoryRows
          key="other"
          environmentId={threadRef.environmentId}
          projectId={props.projectId}
          threadCwd={props.threadCwd}
          taskFolder={taskFolder}
          sections={sections}
          onPick={(repository) => {
            if (taskFolder !== null) {
              void addWorktree(repository);
              return;
            }
            pinRepositoryToThread(threadRef, repository);
            // Pins beyond the visible few would land folded away, out of sight.
            if (pinned.length >= THREAD_REPOSITORY_SECTIONS_VISIBLE) setShowAll(true);
            setIsPickerOpen(false);
          }}
        />
      ) : null}
    </GroupedSection>
  );
}
