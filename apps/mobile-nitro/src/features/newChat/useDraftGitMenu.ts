import { useAtomValue } from "@effect/atom-react";
import { compactBranchLabel } from "@t3tools/client-runtime/checkout-branch";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentProject } from "@t3tools/client-runtime/state/shell";
import {
  requiresDefaultBranchConfirmation,
  resolveQuickAction,
  vcsActionLabelText,
} from "@t3tools/client-runtime/state/vcs";
import { AuthSourceControlWriteScope } from "@t3tools/contracts/auth";
import type { VcsStatusResult } from "@t3tools/contracts/git";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import type { StackNavigationProp } from "nitro-ui-navigation";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { randomUUID } from "../../platform/native.ts";
import type { DetailRoutes } from "../../routes.ts";
import { commandError } from "../../state/forge.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { useEnvironmentScope } from "../../state/server.ts";
import { vcsActionManager, vcsEnvironment } from "../../state/vcs.ts";
import type { HeaderMenu } from "../../ui/NavigationBar.tsx";
import { alert, hideToast, showToast } from "../../ui/uikit.ts";
import { openExistingPullRequest } from "../thread/git/threadGit.ts";
import { compactStatus, quickActionIcon } from "../thread/git/useThreadGitMenu.ts";

let toastTimer: ReturnType<typeof setTimeout> | undefined;

const NO_STATUS = Atom.make(AsyncResult.initial<VcsStatusResult | null>()).pipe(
  Atom.withLabel("nitro:draft-git:no-status"),
);

/**
 * The project checkout's branch and status with its quick action, or null when there is nothing
 * to do: the branch already shows above the composer, and the rest needs a saved thread.
 */
export function useDraftGitMenu(
  project: EnvironmentProject | null,
  navigation: StackNavigationProp<DetailRoutes>,
): HeaderMenu | null {
  const m = useMessages();
  const cwd = project === null || project.workspaceRoot === "" ? null : project.workspaceRoot;
  const environmentId = project?.environmentId ?? null;
  const status = AsyncResult.getOrElse(
    useAtomValue<AsyncResult.AsyncResult<VcsStatusResult | null, unknown>>(
      environmentId === null || cwd === null
        ? NO_STATUS
        : vcsEnvironment.status({ environmentId, input: { cwd } }),
    ),
    () => null,
  );
  const canWrite = useEnvironmentScope(environmentId, AuthSourceControlWriteScope);
  const operationLabel = vcsActionLabelText(
    useAtomValue(vcsActionManager.stateAtom({ environmentId, cwd })),
    m,
  );
  if (project === null || environmentId === null || cwd === null || status?.isRepo !== true) {
    return null;
  }

  const resolved = resolveQuickAction(
    status,
    operationLabel !== null,
    status.isDefaultRef,
    status.hasPrimaryRemote,
    m,
  );
  const quickAction =
    !canWrite && (resolved.kind === "run_pull" || resolved.kind === "run_action")
      ? {
          ...resolved,
          disabled: true,
          hint: m(msg("This connection cannot change source control.")),
        }
      : resolved;
  if (quickAction.disabled && operationLabel === null) return null;

  const fail = (result: Parameters<typeof commandError>[0]) =>
    alert(mNow(msg("Git action failed")), commandError(result) ?? mNow(msg("An error occurred.")));
  const runQuickAction = async () => {
    if (quickAction.disabled) return;
    if (quickAction.kind === "open_pr") {
      openExistingPullRequest(navigation, { environmentId, projectId: project.id }, status);
      return;
    }
    if (quickAction.kind === "run_pull") {
      const result = await runAtomCommand(
        appAtomRegistry,
        vcsEnvironment.pull,
        { environmentId, input: { cwd } },
        { reportFailure: false },
      );
      if (AsyncResult.isFailure(result)) fail(result);
      return;
    }
    if (quickAction.kind !== "run_action" || !quickAction.action) return;
    if (
      status?.refName &&
      quickAction.action !== "commit" &&
      requiresDefaultBranchConfirmation(quickAction.action, status.isDefaultRef)
    ) {
      alert(
        mNow(msg("Choose a feature branch")),
        mNow(msg("Switch branches before publishing changes from this draft.")),
      );
      return;
    }
    const result = await runAtomCommand(
      appAtomRegistry,
      vcsActionManager.runStackedAction({ environmentId, cwd }),
      {
        actionId: randomUUID(),
        action: quickAction.action,
        projectId: project.id,
        // The server refuses if the checkout moved off the branch this menu showed.
        ...(status?.refName ? { expectedBranch: status.refName } : {}),
      },
      { reportFailure: false },
    );
    if (AsyncResult.isFailure(result)) {
      fail(result);
      return;
    }
    const { title, description } = result.value.toast;
    clearTimeout(toastTimer);
    showToast({
      message: description ? `${title}\n${description}` : title,
      actionTitle: "",
      onAction: () => {},
      onDismiss: () => clearTimeout(toastTimer),
    });
    // oxlint-disable-next-line react/globals -- one toast shows app-wide, so its hide timer is module state; this runs in the menu action handler, not during render
    toastTimer = setTimeout(hideToast, 5_000);
  };

  return {
    id: "git",
    title: m(msg("Git controls")),
    icon: "point.topleft.down.curvedto.point.bottomright.up",
    items: [
      {
        id: "git-status",
        title: compactBranchLabel(status.refName ?? m(msg("Detached HEAD"))),
        icon: "point.topleft.down.curvedto.point.bottomright.up",
        disabled: true,
        subtitle: compactStatus(status, m),
        onPress: () => {},
      },
      {
        id: "git-quick-action",
        title: quickAction.label,
        icon: quickActionIcon(quickAction.kind, quickAction.action),
        disabled: quickAction.disabled,
        ...(quickAction.disabled
          ? { subtitle: quickAction.hint ?? m(msg("This action is unavailable.")) }
          : {}),
        onPress: () => void runQuickAction(),
      },
    ],
  };
}
