import {
  projectHasReadyProvider,
  resolveDefaultNewThreadProject,
  resolveNewThreadProject,
} from "@t3tools/client-runtime/state/new-thread-project";
import { isScratchProject } from "@t3tools/client-runtime/state/projects";
import type { EnvironmentProject } from "@t3tools/client-runtime/state/shell";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";

import { appAtomRegistry } from "./atom-registry";
import { offlineEnvironmentIdsAtom } from "./offline-environments";
import { connectedEnvironmentIdsAtom } from "./presentation";
import { readMobileProjectGroupingSettings } from "./project-grouping";
import { environmentProjects } from "./projects";
import { environmentServerConfigsAtom } from "./server";
import { readEnvironmentScope } from "./session";
import { environmentThreadShells } from "./threads";

function newThreadProjectInput(project: EnvironmentProject) {
  const configs = appAtomRegistry.get(environmentServerConfigsAtom);
  const connectedIds = appAtomRegistry.get(connectedEnvironmentIdsAtom);
  const offlineIds = appAtomRegistry.get(offlineEnvironmentIdsAtom);
  return {
    project,
    projects: appAtomRegistry.get(environmentProjects.projectsAtom),
    settings: readMobileProjectGroupingSettings(),
    hasReadyProvider: ({ environmentId, id }: EnvironmentProject) =>
      projectHasReadyProvider(
        connectedIds.includes(environmentId) &&
          readEnvironmentScope(environmentId, AuthOrchestrationOperateScope),
        configs.get(environmentId),
        id,
      ),
    isOffline: ({ environmentId }: EnvironmentProject) => offlineIds.has(environmentId),
  };
}

/** Where a new thread opens when the user named `project` but not a machine. */
export function readNewThreadProject(project: EnvironmentProject): EnvironmentProject {
  return resolveNewThreadProject(newThreadProjectInput(project));
}

/** Where a new thread opens when `project` is only the one used last. */
export function readDefaultNewThreadProject(project: EnvironmentProject): EnvironmentProject {
  const configs = appAtomRegistry.get(environmentServerConfigsAtom);
  const input = newThreadProjectInput(project);
  return resolveDefaultNewThreadProject({
    ...input,
    projects: input.projects.filter(
      (entry) => !isScratchProject(entry, configs.get(entry.environmentId)?.scratchWorkspaceRoot),
    ),
    threads: appAtomRegistry.get(environmentThreadShells.navigationThreadShellsAtom),
  });
}
