import * as Schema from "effect/Schema";

import { TrimmedNonEmptyString } from "./baseSchemas.ts";

// Apart from machineAgent.ts so settings.ts can use it without importing the telemetry contracts.

export const MachineHostId = TrimmedNonEmptyString.check(
  Schema.isMaxLength(128),
  Schema.isPattern(/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/),
);
export type MachineHostId = typeof MachineHostId.Type;

/** An SSH-only machine this server reports on, kept in server settings. */
export const MachineHostConfig = Schema.Struct({
  id: MachineHostId,
  label: TrimmedNonEmptyString,
  /** An SSH config host or `user@host`. */
  target: TrimmedNonEmptyString.check(Schema.isPattern(/^[^\s-][^\s]*$/)),
  /** User units the agent reports on and may restart. */
  watchedServices: Schema.optionalKey(Schema.Array(TrimmedNonEmptyString)),
});
export type MachineHostConfig = typeof MachineHostConfig.Type;

export const MachineHostConfigs = Schema.Array(MachineHostConfig);
