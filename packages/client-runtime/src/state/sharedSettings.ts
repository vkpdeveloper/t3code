import type { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";
import type {
  CodexMcpToolApproval,
  ServerSettings,
  ServerSettingsPatch,
} from "@t3tools/contracts/settings";
import { applyServerSettingsPatch } from "@t3tools/shared/serverSettings";
import { msg } from "gt-i18n";
import type { ProjectGroup } from "./projectGrouping.ts";
import type { EnvironmentConnectionPhase } from "../connection/presentation.ts";

interface SettingsEnvironmentState {
  readonly connection: { readonly phase: EnvironmentConnectionPhase };
  readonly serverConfig: object | null;
}

export function supportsSharedSettingsSync(environment: SettingsEnvironmentState): boolean {
  return environment.connection.phase === "connected" && environment.serverConfig !== null;
}

/** Connecting, or connected with its server config still arriving. */
export function isServerConfigPending(environment: SettingsEnvironmentState): boolean {
  return (
    environment.connection.phase === "connecting" ||
    (environment.connection.phase === "connected" && environment.serverConfig === null)
  );
}

/** Settings should say Loading, not "connect an environment": none is ready, but one is on its way. */
export function isSettingsConfigPending(environments: Iterable<SettingsEnvironmentState>): boolean {
  let pending = false;
  for (const environment of environments) {
    if (supportsSharedSettingsSync(environment)) return false;
    pending ||= isServerConfigPending(environment);
  }
  return pending;
}

/** Like `isSettingsConfigPending`, over the selected environments; a selected project waits only for its own. */
export function isSettingsScopeConfigPending(
  environments: Iterable<readonly [EnvironmentId, SettingsEnvironmentState]>,
  scope: {
    readonly selectedIds: ReadonlySet<EnvironmentId> | null;
    readonly selectedProjectKey: string | null;
    readonly projectGroups: readonly ProjectGroup[];
  },
): boolean {
  const members =
    scope.selectedProjectKey === null
      ? null
      : (scope.projectGroups.find((group) => group.key === scope.selectedProjectKey)?.members ??
        []);
  const inScope: SettingsEnvironmentState[] = [];
  for (const [environmentId, environment] of environments) {
    if (scope.selectedIds !== null && !scope.selectedIds.has(environmentId)) continue;
    if (
      members !== null &&
      !members.some((member) => member.project.environmentId === environmentId)
    ) {
      continue;
    }
    inScope.push(environment);
  }
  return isSettingsConfigPending(inScope);
}

/** A settings save shown before its environment sends the new settings back. */
export interface PendingSettingsSave {
  readonly environmentId: EnvironmentId;
  readonly patch: ServerSettingsPatch;
  /** The server's answer, which shows only until the settings it was saved `over` are replaced. */
  readonly saved?: { readonly settings: ServerSettings; readonly over: ServerSettings };
}

export function withPendingSettings<
  E extends {
    readonly environmentId: EnvironmentId;
    readonly serverConfig: { readonly settings: ServerSettings };
  },
>(environments: readonly E[], pending: readonly PendingSettingsSave[]): readonly E[] {
  if (pending.length === 0) return environments;
  return environments.map((environment) => {
    const { serverConfig } = environment;
    const settings = pending.reduce((current, save) => {
      if (save.environmentId !== environment.environmentId) return current;
      if (save.saved === undefined) return applyServerSettingsPatch(current, save.patch);
      return save.saved.over === serverConfig.settings ? save.saved.settings : current;
    }, serverConfig.settings);
    return settings === serverConfig.settings
      ? environment
      : { ...environment, serverConfig: { ...serverConfig, settings } };
  });
}

/** Without `saved` the save failed and its values go back. An answer replaces the ones before it. */
export function settlePendingSettings(
  pending: readonly PendingSettingsSave[],
  settled: PendingSettingsSave,
  saved?: PendingSettingsSave["saved"],
): readonly PendingSettingsSave[] {
  return pending.flatMap((save) => {
    if (save === settled) return saved === undefined ? [] : [{ ...save, saved }];
    const replaced =
      saved !== undefined &&
      save.saved !== undefined &&
      save.environmentId === settled.environmentId;
    return replaced ? [] : [save];
  });
}

export const T3_TOOLS_TITLE = msg("T3 Code tools");
export const alwaysAllowedCount = (count: number) => msg`${{ count }} always allowed`;

export function projectToolApprovals(
  targets: readonly {
    readonly environment: { readonly environmentId: EnvironmentId; readonly label: string };
    readonly projectId: ProjectId | null;
    readonly settings: ServerSettings;
  }[],
  groups: readonly ProjectGroup[],
) {
  return targets.flatMap(({ environment, projectId, settings }) =>
    settings.codexMcpToolApprovals
      .filter((approval) => projectId === null || approval.projectId === projectId)
      .map((approval) => {
        const group = groups.find(({ members }) =>
          members.some(
            ({ project }) =>
              project.environmentId === environment.environmentId &&
              project.id === approval.projectId,
          ),
        );
        const local = group?.members.filter(
          ({ project }) => project.environmentId === environment.environmentId,
        );
        const checkout =
          local && local.length > 1
            ? local.find(({ project }) => project.id === approval.projectId)?.project.workspaceRoot
            : group?.label;
        const provider =
          settings.providerInstances[approval.instanceId]?.displayName ??
          (approval.instanceId === "codex" ? "Codex" : approval.instanceId);
        return {
          approval,
          environmentId: environment.environmentId,
          detail: [checkout ?? approval.projectId, provider, environment.label].join(" · "),
        };
      }),
  );
}

// Only revoke grants the user could see, even if another device saves one during the reset.
export function revokeToolApprovalWrites(
  entries: readonly {
    readonly environmentId: EnvironmentId;
    readonly approval: CodexMcpToolApproval;
  }[],
) {
  const byEnvironment = new Map<EnvironmentId, CodexMcpToolApproval[]>();
  for (const { environmentId, approval } of entries) {
    const approvals = byEnvironment.get(environmentId) ?? [];
    approvals.push(approval);
    byEnvironment.set(environmentId, approvals);
  }
  return Array.from(byEnvironment, ([environmentId, approvals]) => ({
    environmentId,
    patch: { revokeCodexMcpToolApprovals: approvals },
  }));
}
