import { useAtomValue } from "@effect/atom-react";
import { createDriftEnvironmentAtoms } from "@t3tools/client-runtime/state/drift";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { DriftState } from "@t3tools/contracts/drift";
import * as AsyncResult from "effect/reactivity/AsyncResult";

import { connectionAtomRuntime } from "../connection/runtime";

export const driftEnvironment = createDriftEnvironmentAtoms(connectionAtomRuntime);

/** Drift's session on the environment; null before the server answers or on an older server. */
export function useDriftState(environmentId: EnvironmentId): DriftState | null {
  const result = useAtomValue(driftEnvironment.state({ environmentId, input: {} }));
  return AsyncResult.isSuccess(result) ? result.value : null;
}
