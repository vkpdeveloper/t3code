import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { createContext, use } from "react";

import { createPublishedValue, usePublishedValue } from "../lib/publishedValue";

export type ActiveNewTask = { readonly pendingKey: string | null } | null;

/** Wraps the whole app, so the new-task flow publishes through a store that never changes. */
export const ActiveNewTaskContext = createContext(createPublishedValue<ActiveNewTask>(null));

export function useActiveNewTask() {
  return usePublishedValue(use(ActiveNewTaskContext));
}

// Its own context, so a reader of the id alone skips the new-task flow's other changes.
export const ActiveNewTaskEnvironmentContext = createContext<EnvironmentId | null>(null);

/** The machine the active new-task draft would start on, or null with no active draft. */
export function useActiveNewTaskEnvironmentId() {
  return use(ActiveNewTaskEnvironmentContext);
}
