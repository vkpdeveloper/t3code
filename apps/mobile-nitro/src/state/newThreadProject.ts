import {
  latestThreadProject,
  projectHasReadyProvider,
  resolveDefaultNewThreadProject,
  resolveNewThreadProject,
} from "@t3tools/client-runtime/state/new-thread-project";
import { isScratchProject } from "@t3tools/client-runtime/state/projects";
import type {
  EnvironmentProject,
  EnvironmentThreadShell,
} from "@t3tools/client-runtime/state/shell";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as Atom from "effect/reactivity/Atom";

import { environmentCatalog } from "./environments.ts";
import { readPreferences } from "./preferences.ts";
import { appAtomRegistry } from "./registry.ts";
import {
  connectedEnvironmentIdsAtom,
  environmentOperateScopesAtom,
  environmentServerConfigsAtom,
  offlineEnvironmentIdsAtom,
} from "./threadList.ts";
import { environmentProjects, environmentThreadShells } from "./threads.ts";

type AtomReader = <A>(atom: Atom.Atom<A>) => A;
const readNow: AtomReader = (atom) => appAtomRegistry.get(atom);

function newThreadProjectInput(get: AtomReader, project: EnvironmentProject) {
  const configs = get(environmentServerConfigsAtom);
  const connectedIds = get(connectedEnvironmentIdsAtom);
  const operateScopes = get(environmentOperateScopesAtom);
  const offlineIds = get(offlineEnvironmentIdsAtom);
  return {
    project,
    projects: get(environmentProjects.projectsAtom),
    settings: {
      sidebarProjectGroupingMode: readPreferences().projectGroupingMode,
      sidebarProjectGroupingOverrides: {},
    },
    hasReadyProvider: ({ environmentId, id }: EnvironmentProject) =>
      projectHasReadyProvider(
        connectedIds.includes(environmentId) &&
          operateScopes.get(environmentId)?.canOperate === true,
        configs.get(environmentId),
        id,
      ),
    isOffline: ({ environmentId }: EnvironmentProject) => offlineIds.has(environmentId),
  };
}

/** Where a new thread opens when the user named `project` but not a machine. */
export function readNewThreadProject(project: EnvironmentProject): EnvironmentProject {
  return resolveNewThreadProject(newThreadProjectInput(readNow, project));
}

/**
 * The project a draft without one opens on, from its environment's `projects`: the one with the
 * latest thread, else the first listed. Without `useLastProject`, only a sole project.
 */
export function newChatFallbackProject(input: {
  readonly environmentId: EnvironmentId | null;
  readonly projects: ReadonlyArray<EnvironmentProject>;
  readonly threads: ReadonlyArray<EnvironmentThreadShell>;
  readonly useLastProject: boolean;
}): EnvironmentProject | null {
  const { environmentId, projects, threads, useLastProject } = input;
  if (environmentId === null) return null;
  if (!useLastProject) return projects.length === 1 ? (projects[0] ?? null) : null;
  return latestThreadProject(projects, threads) ?? projects[0] ?? null;
}

interface NewChatSeed {
  readonly environmentId: EnvironmentId | null;
  readonly projectId: EnvironmentProject["id"] | null;
}

/** `seed`, moved to another machine while its own cannot run the project the draft would open on. */
function newChatSeed(get: AtomReader, seed: NewChatSeed): NewChatSeed {
  const configs = get(environmentServerConfigsAtom);
  const connectedIds = get(connectedEnvironmentIdsAtom);
  const allProjects = get(environmentProjects.projectsAtom);
  const projects = allProjects.filter(
    (entry) => !isScratchProject(entry, configs.get(entry.environmentId)?.scratchWorkspaceRoot),
  );
  const threads = get(environmentThreadShells.navigationThreadShellsAtom);
  const environmentId =
    seed.environmentId ??
    [...get(environmentCatalog.catalogValueAtom).entries.keys()].find((id) =>
      connectedIds.includes(id),
    ) ??
    null;
  const project =
    allProjects.find(
      (entry) => entry.environmentId === seed.environmentId && entry.id === seed.projectId,
    ) ??
    newChatFallbackProject({
      environmentId,
      projects: projects.filter((entry) => entry.environmentId === environmentId),
      threads,
      useLastProject: readPreferences().useLastProjectForNewThreads,
    });
  if (project === null) return seed;
  const target = resolveDefaultNewThreadProject({
    ...newThreadProjectInput(get, project),
    projects,
    threads,
  });
  return target === project ? seed : { environmentId: target.environmentId, projectId: target.id };
}

export const readNewChatSeed = (seed: NewChatSeed): NewChatSeed => newChatSeed(readNow, seed);

/** Follows where `seed` would open now, as machines connect. Returns how to stop. */
export function watchNewChatSeed(
  seed: NewChatSeed,
  onSeed: (seed: NewChatSeed) => void,
): () => void {
  return appAtomRegistry.subscribe(
    Atom.make((get) => newChatSeed(get, seed)),
    onSeed,
    { immediate: true },
  );
}
