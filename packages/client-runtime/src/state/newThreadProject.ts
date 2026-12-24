import type { ProjectId } from "@t3tools/contracts/baseSchemas";
import { isManagedDriverAllowed } from "@t3tools/contracts/managedPolicy";
import { isProviderDriverKind } from "@t3tools/contracts/providerInstance";
import type { ServerConfig, ServerProvider } from "@t3tools/contracts/server";
import { resolveReportedProviderEnabled } from "@t3tools/contracts/settings";

import type { EnvironmentProject, EnvironmentThreadShell } from "./models.ts";
import {
  deriveLogicalProjectKeyFromSettings,
  isPickableProjectMember,
  selectGroupDefaultProject,
  type ProjectGroupingSettings,
} from "./projectGrouping.ts";
import { isProviderSnapshotPickerReady } from "./providerInstanceDisplay.ts";

type ProviderSettings = Pick<
  ServerConfig["settings"],
  "providerInstances" | "projectSettingsOverrides"
>;

/**
 * A provider whose first check has not finished. Placeholders report it as not installed, or, for
 * one bundled with the server, without a version.
 */
const isAwaitingFirstCheck = ({ installed, status, version }: ServerProvider) =>
  status === "disabled" || (status === "warning" && (!installed || version === null));

/**
 * Whether the project's machine has a provider that can start a thread. Null while that is
 * unknown: the machine is not connected, or a provider's first check is still pending.
 */
export function projectHasReadyProvider(
  connected: boolean,
  config:
    | {
        readonly providers: ReadonlyArray<ServerProvider>;
        readonly settings?: ProviderSettings | undefined;
        readonly managedPolicy?: ServerConfig["managedPolicy"] | undefined;
      }
    | undefined,
  projectId: ProjectId,
): boolean | null {
  if (!connected || config === undefined) return null;
  const { managedPolicy, providers, settings } = config;
  const usable = providers.filter(
    (provider) =>
      (!isProviderDriverKind(provider.driver) ||
        isManagedDriverAllowed(managedPolicy, provider.driver)) &&
      (settings
        ? resolveReportedProviderEnabled(settings, projectId, provider)
        : provider.enabled) &&
      provider.availability !== "unavailable" &&
      provider.auth.status !== "unauthenticated",
  );
  if (usable.some(isProviderSnapshotPickerReady)) return true;
  return usable.some(isAwaitingFirstCheck) ? null : false;
}

/**
 * The checkout a new thread opens on when nobody picked a machine: `project`, unless its machine
 * has no ready provider and another of the group's `members` is on one that does.
 */
export function selectProjectWithProvider<TProject extends EnvironmentProject>(
  project: TProject,
  members: ReadonlyArray<TProject>,
  hasReadyProvider: (project: TProject) => boolean | null,
): TProject {
  if (hasReadyProvider(project) !== false) return project;
  return (
    selectGroupDefaultProject(
      members.filter(
        (member) =>
          member.environmentId !== project.environmentId &&
          isPickableProjectMember(member) &&
          hasReadyProvider(member) === true,
      ),
    ) ?? project
  );
}

interface NewThreadProjectInput<TProject extends EnvironmentProject> {
  readonly project: TProject;
  readonly projects: ReadonlyArray<TProject>;
  readonly settings: ProjectGroupingSettings;
  readonly hasReadyProvider: (project: TProject) => boolean | null;
  /** Set to also leave a machine that does not answer. */
  readonly isOffline?: (project: TProject) => boolean;
}

/** `selectProjectWithProvider` over the checkouts `settings` group with `project`. */
export function resolveNewThreadProject<TProject extends EnvironmentProject>(
  input: NewThreadProjectInput<TProject>,
): TProject {
  const { project, projects, settings } = input;
  const hasReadyProvider = (candidate: TProject) =>
    input.isOffline?.(candidate) === true ? false : input.hasReadyProvider(candidate);
  if (hasReadyProvider(project) !== false) return project;
  const groupKey = deriveLogicalProjectKeyFromSettings(project, settings);
  return selectProjectWithProvider(
    project,
    projects.filter(
      (candidate) => deriveLogicalProjectKeyFromSettings(candidate, settings) === groupKey,
    ),
    hasReadyProvider,
  );
}

type ProjectThread = Pick<
  EnvironmentThreadShell,
  "environmentId" | "projectId" | "archivedAt" | "updatedAt"
>;

/** The one of `projects` with the latest unarchived thread. */
export function latestThreadProject<TProject extends EnvironmentProject>(
  projects: ReadonlyArray<TProject>,
  threads: ReadonlyArray<ProjectThread>,
): TProject | null {
  let latest: { readonly project: TProject; readonly time: number } | null = null;
  for (const thread of threads) {
    const time = Date.parse(thread.updatedAt);
    if (thread.archivedAt !== null || (latest !== null && time <= latest.time)) continue;
    const project = projects.find(
      ({ environmentId, id }) => environmentId === thread.environmentId && id === thread.projectId,
    );
    if (project !== undefined) latest = { project, time };
  }
  return latest?.project ?? null;
}

/**
 * Where a new thread opens when nobody named its project: `resolveNewThreadProject`, or, while
 * that leaves it on an offline machine, the project last worked in on a machine that can run it.
 */
export function resolveDefaultNewThreadProject<TProject extends EnvironmentProject>(
  input: NewThreadProjectInput<TProject> & {
    readonly threads: ReadonlyArray<ProjectThread>;
    readonly isOffline: (project: TProject) => boolean;
  },
): TProject {
  const target = resolveNewThreadProject(input);
  if (!input.isOffline(target)) return target;
  const runnable = input.projects.filter(
    (project) => isPickableProjectMember(project) && input.hasReadyProvider(project) === true,
  );
  return latestThreadProject(runnable, input.threads) ?? runnable[0] ?? target;
}
