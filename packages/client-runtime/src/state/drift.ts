import { WS_METHODS } from "@t3tools/contracts/rpc";
import * as Atom from "effect/reactivity/Atom";

import type { EnvironmentRegistry } from "../connection/registry.ts";
import {
  createEnvironmentRpcCommand,
  createEnvironmentRpcSubscriptionAtomFamily,
} from "./runtime.ts";

/** Drift's own agent session on an environment: its state, and what the desktop app sends it. */
export function createDriftEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  return {
    state: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:drift:state",
      tag: WS_METHODS.driftSubscribe,
      idleTtlMs: 0,
    }),
    start: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:drift:start",
      tag: WS_METHODS.driftStart,
    }),
    say: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:drift:say",
      tag: WS_METHODS.driftSay,
    }),
    stop: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:drift:stop",
      tag: WS_METHODS.driftStop,
    }),
    end: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:drift:end",
      tag: WS_METHODS.driftEnd,
    }),
    transcribe: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:drift:transcribe",
      tag: WS_METHODS.driftTranscribe,
    }),
  };
}
