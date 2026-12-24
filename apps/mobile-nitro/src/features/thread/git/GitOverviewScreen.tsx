import { resolveCheckoutBranch } from "@t3tools/client-runtime/checkout-branch";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  gitRepositoryRouteParams,
  gitRepositoryTargetFromRoute,
} from "@t3tools/client-runtime/state/thread-git-target";
import type { ThreadRepositorySection } from "@t3tools/client-runtime/state/thread-repositories";
import {
  buildMenuItems,
  type GitActionMenuItem,
  getGitActionDisabledReason,
} from "@t3tools/client-runtime/state/vcs";
import { msg, plural, part, select } from "gt-i18n";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../../i18n/messages.ts";
import { filesystemEnvironment } from "../../../state/filesystem.ts";
import { useOptionalAtomValue } from "../../../state/optionalAtom.ts";
import { appAtomRegistry } from "../../../state/registry.ts";
import { useInspectorPane } from "../../../navigation/splitView.ts";
import type { DetailRoutes } from "../../../routes.ts";
import { GroupedRow, GroupedSection } from "../../../ui/Grouped.tsx";
import { NavigationBar } from "../../../ui/NavigationBar.tsx";
import { ScrollPage } from "../../../ui/ScrollPage.tsx";
import { useTheme } from "../../../ui/theme.ts";
import { copyText } from "../../../ui/uikit.ts";
import {
  openExistingPullRequest,
  pullThreadBranch,
  refreshThreadGitStatus,
  runThreadGitActionWithPrompt,
  termKind,
  useThreadGit,
} from "./threadGit.ts";
import { ThreadRepositoryRows } from "./ThreadRepositoryRows.tsx";
import { unpinRepositoryFromThread, useThreadRepositoryPins } from "./threadRepositoryPins.ts";
import { statusSummary } from "./useThreadGitMenu.ts";

const ITEM_ICONS: Record<GitActionMenuItem["icon"], string> = {
  commit: "checkmark.circle",
  push: "arrow.up.circle",
  pr: "arrow.up.right.circle",
};

export interface GitOverviewInspectorProps {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly onReviewChanges?: () => void;
}

/**
 * apps/mobile's GitOverviewSheet: commit, push and PR, pull, the thread's repositories, review,
 * branches, the worktree. With `repositoryCwd`, the same for a tracked repository beside the thread.
 */
export function GitOverviewScreen(props?: { readonly inspector?: GitOverviewInspectorProps }) {
  const theme = useTheme();
  const m = useMessages();
  const noWrite = m(msg("This connection cannot change source control."));
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const routeParams = useRoute().params as DetailRoutes["GitOverview"];
  const inspectorPane = useInspectorPane();
  const inspector = props?.inspector;
  const openFromInspector = (present: () => void) => {
    if (inspectorPane?.presentedInSheet) inspectorPane.closeAndRun(present);
    else present();
  };
  const environmentId = inspector?.environmentId ?? routeParams.environmentId;
  const threadId = inspector?.threadId ?? routeParams.threadId;
  const [threadRef] = useState(() => ({
    environmentId,
    threadId,
  }));
  // A tracked repository instead of the thread's own folder: thread-only rows stay off for it.
  const repository =
    inspector === undefined ? gitRepositoryTargetFromRoute(routeParams) : undefined;
  const git = useThreadGit(threadRef, repository);
  const { status, target, project, threadWorktreePath } = git;
  const busy = git.operationLabel !== null;
  const isRepo = status?.isRepo ?? true;
  const [refreshing, setRefreshing] = useState(false);
  const pinned = useThreadRepositoryPins(threadRef);
  const isPinnedRepository =
    repository !== undefined && pinned.some((pin) => pin.repositoryPath === repository.key);

  // A plain folder that tracks repositories has no branch of its own; its turns still have diffs.
  const projectRepositoryCount = project?.trackedFolders?.length ?? 0;
  const trackedRepositoryCount = isRepo || repository !== undefined ? 0 : projectRepositoryCount;
  // A worktree thread reaches tracked repositories only through its own task folder.
  const taskFolderAtom =
    threadWorktreePath !== null && projectRepositoryCount > 0
      ? filesystemEnvironment.taskFolder({
          environmentId,
          input: { worktreePath: threadWorktreePath },
        })
      : null;
  const taskFolderResult = useOptionalAtomValue(taskFolderAtom);
  const taskFolder =
    taskFolderResult === null
      ? null
      : (AsyncResult.getOrElse(taskFolderResult, () => null)?.taskFolder ?? null);
  // Also for a project that tracks nothing: a thread can change a submodule.
  const listsRepositories = repository === undefined && project !== null;
  const reachesTracked =
    projectRepositoryCount > 0 && (threadWorktreePath === null || taskFolder !== null);
  const title =
    repository !== undefined
      ? repository.name
      : trackedRepositoryCount > 0
        ? // A task folder's plain project folder has no branch; its repositories are on the thread's.
          ((taskFolder === null ? null : git.shell?.branch) ??
          project?.title ??
          m(msg("Repositories")))
        : (resolveCheckoutBranch(status, git.shell?.branch ?? null) ?? m(msg("Detached HEAD")));
  const summary =
    repository !== undefined
      ? status?.isRepo
        ? `${status.refName ?? m(msg("Detached HEAD"))} · ${statusSummary(status, m)}`
        : statusSummary(status, m)
      : taskFolder !== null && trackedRepositoryCount > 0
        ? m(
            msg`${plural({ count: taskFolder.repositories.length }, { one: part`${{ count: taskFolder.repositories.length }} repository worktree`, other: part`${{ count: taskFolder.repositories.length }} repository worktrees` })}`,
          )
        : trackedRepositoryCount > 0
          ? m(
              msg`${plural({ count: trackedRepositoryCount }, { one: part`${{ count: trackedRepositoryCount }} repository`, other: part`${{ count: trackedRepositoryCount }} repositories` })}`,
            )
          : statusSummary(status, m);

  const openRepository = (section: ThreadRepositorySection) => {
    const params = {
      ...threadRef,
      ...gitRepositoryRouteParams({ key: section.cwd, cwd: section.cwd, name: section.name }),
    };
    // A sheet swaps in place, so closing the repository or running an action lands on the thread.
    if (inspector === undefined) navigation.replace("GitOverview", params);
    else openFromInspector(() => navigation.push("GitOverview", params));
  };

  const items = (
    isRepo ? buildMenuItems(status, busy, status?.hasPrimaryRemote ?? false, m) : []
  ).map((item) => {
    const blocked = !git.canWrite && item.kind !== "open_pr";
    return {
      item: { ...item, disabled: item.disabled || blocked },
      reason: blocked
        ? noWrite
        : getGitActionDisabledReason(
            {
              item,
              gitStatus: status,
              isBusy: busy,
              hasOriginRemote: status?.hasPrimaryRemote ?? false,
            },
            m,
          ),
    };
  });

  const detail = (item: GitActionMenuItem): string | undefined => {
    if (status === null) return undefined;
    if (item.dialogAction === "commit" && status.hasWorkingTreeChanges) {
      const fileCount = status.workingTree.fileCount ?? status.workingTree.files.length;
      return m(
        msg`${plural({ count: fileCount }, { one: part`${{ count: fileCount }} file changed`, other: part`${{ count: fileCount }} files changed` })}`,
      );
    }
    if (item.dialogAction === "push" && status.aheadCount > 0) {
      return m(
        msg`${plural({ count: status.aheadCount }, { one: part`${{ count: status.aheadCount }} commit ahead`, other: part`${{ count: status.aheadCount }} commits ahead` })}`,
      );
    }
    if (item.kind === "open_pr" && status.pr?.number != null) {
      return m(
        msg`${select({ term: termKind(status) }, { mr: part`MR #${{ number: status.pr.number }} ${select({ state: status.pr.state ?? "open" }, { open: "open", closed: "closed", merged: "merged", other: part`${{ state: status.pr.state ?? "open" }}` })}`, cr: part`change request #${{ number: status.pr.number }} ${select({ state: status.pr.state ?? "open" }, { open: "open", closed: "closed", merged: "merged", other: part`${{ state: status.pr.state ?? "open" }}` })}`, other: part`PR #${{ number: status.pr.number }} ${select({ state: status.pr.state ?? "open" }, { open: "open", closed: "closed", merged: "merged", other: part`${{ state: status.pr.state ?? "open" }}` })}` })}`,
      );
    }
    return undefined;
  };

  const press = (item: GitActionMenuItem) => {
    if (item.disabled || target === null) return;
    if (item.kind === "open_pr") {
      openFromInspector(() => openExistingPullRequest(navigation, target, status));
      return;
    }
    if (!git.canWrite) return;
    if (item.dialogAction === "commit") {
      openFromInspector(() =>
        navigation.push("GitCommit", {
          ...threadRef,
          ...gitRepositoryRouteParams(repository),
        }),
      );
      return;
    }
    const action = item.dialogAction === "push" ? "push" : "create_pr";
    void runThreadGitActionWithPrompt(
      navigation,
      { target, status, canWrite: git.canWrite, canChangeBranch: git.canChangeBranch },
      { action },
    );
  };

  const refresh = async () => {
    if (target === null || refreshing) return;
    setRefreshing(true);
    await refreshThreadGitStatus(target);
    setRefreshing(false);
  };

  const behind = status?.behindCount ?? 0;
  const worktreePath = repository === undefined ? (target?.worktreePath ?? null) : null;
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{
          text: title,
          subtitle: git.operationLabel ?? summary,
        }}
        actions={{
          items: [
            {
              id: "refresh",
              title: m(msg("Refresh repository status")),
              systemImage: "arrow.clockwise",
            },
          ],
          onSelect: () => void refresh(),
        }}
      />
      <ScrollPage
        gap={24}
        paddingTop={16}
        paddingBottom={24}
        paddingHorizontal={16}
        refreshControl={{ refreshing, onRefresh: () => void refresh() }}
      >
        {items.length > 0 || behind > 0 ? (
          <GroupedSection key="actions">
            {[
              ...items.map(({ item, reason }) => (
                <GroupedRow
                  key={`${item.id}-${item.label}`}
                  icon={ITEM_ICONS[item.icon]}
                  title={item.label}
                  {...((reason ?? detail(item)) === undefined
                    ? {}
                    : { subtitle: reason ?? detail(item) })}
                  disabled={item.disabled}
                  onPress={() => press(item)}
                />
              )),
              ...(behind > 0
                ? [
                    <GroupedRow
                      key="pull"
                      icon="arrow.down.circle"
                      title={m(msg("Pull latest"))}
                      subtitle={
                        git.canWrite
                          ? m(
                              msg`${plural({ count: behind }, { one: part`${{ count: behind }} commit behind upstream`, other: part`${{ count: behind }} commits behind upstream` })}`,
                            )
                          : noWrite
                      }
                      disabled={!git.canWrite || busy || !isRepo}
                      onPress={() => {
                        if (target !== null) void pullThreadBranch(target);
                      }}
                    />,
                  ]
                : []),
            ]}
          </GroupedSection>
        ) : null}
        {listsRepositories ? (
          <ThreadRepositoryRows
            key="repositories"
            threadRef={threadRef}
            projectId={project.id}
            threadCwd={target?.cwd ?? null}
            taskFolder={taskFolder}
            reachesTracked={reachesTracked}
            onTaskFolderChange={() => {
              if (taskFolderAtom !== null) appAtomRegistry.refresh(taskFolderAtom);
            }}
            explainsEmpty={!isRepo}
            onOpen={openRepository}
          />
        ) : null}
        {repository === undefined ? (
          <GroupedSection key="navigate">
            <GroupedRow
              icon="text.bubble"
              title={m(msg("Review changes"))}
              subtitle={
                trackedRepositoryCount > 0
                  ? m(msg("Inspect turn diffs"))
                  : m(msg("Inspect changes, uncommitted edits, and turn diffs"))
              }
              disabled={busy || !(isRepo || trackedRepositoryCount > 0)}
              chevron
              onPress={() => {
                if (inspector?.onReviewChanges !== undefined) {
                  openFromInspector(inspector.onReviewChanges);
                } else if (inspector !== undefined) {
                  openFromInspector(() => navigation.push("ThreadReview", threadRef));
                } else {
                  navigation.replace("ThreadReview", threadRef);
                }
              }}
            />
            <GroupedRow
              icon="point.topleft.down.curvedto.point.bottomright.up"
              title={m(msg("Branches & worktrees"))}
              subtitle={
                git.canChangeBranch
                  ? m(msg("Switch branch, create branch, or move to a worktree"))
                  : m(msg("View branches and worktrees"))
              }
              disabled={busy || !isRepo}
              chevron
              onPress={() => openFromInspector(() => navigation.push("GitBranches", threadRef))}
            />
          </GroupedSection>
        ) : isPinnedRepository ? (
          <GroupedSection key="pin">
            <GroupedRow
              icon="pin.slash"
              title={m(msg("Remove from this thread"))}
              subtitle={m(msg("The repository stays tracked by the project"))}
              disabled={busy}
              onPress={() => {
                unpinRepositoryFromThread(threadRef, repository.key);
                navigation.goBack();
              }}
            />
          </GroupedSection>
        ) : null}
        {worktreePath === null ? null : (
          <GroupedSection key="worktree" title={m(msg("Worktree"))}>
            <View layout={{ paddingLeft: 18, paddingRight: 18, paddingTop: 14, paddingBottom: 14 }}>
              <Text fontSize={14} color={theme.secondary} numberOfLines={0}>
                {worktreePath}
              </Text>
            </View>
            <GroupedRow
              icon="doc.on.doc"
              title={m(msg("Copy path"))}
              onPress={() => copyText(worktreePath)}
            />
          </GroupedSection>
        )}
      </ScrollPage>
    </View>
  );
}
