import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

/**
 * Cua Driver's own installer, as setup runs it and offers it to copy. `--no-connect` keeps it from
 * adding Cua to Claude Code, Codex and Cursor's own MCP config; it needs no sudo.
 */
export const CUA_DRIVER_INSTALL_COMMAND =
  'CUA_DRIVER_RS_TELEMETRY_ENABLED=0 /bin/bash -c "$(curl -fsSL https://cua.ai/driver/install.sh)" -- --no-connect --no-test --no-modify-path';

export const ComputerUseErrorReason = Schema.Literals([
  "unsupported",
  "notInstalled",
  "actionFailed",
  "timeout",
]);
export type ComputerUseErrorReason = typeof ComputerUseErrorReason.Type;

/** `detail` is what went wrong, often in Cua Driver's own words. */
export class ComputerUseError extends Schema.TaggedError<ComputerUseError>()("ComputerUseError", {
  reason: ComputerUseErrorReason,
  detail: Schema.String,
}) {
  override get message(): string {
    return this.detail;
  }
}

export const isComputerUseError = Schema.is(ComputerUseError);

export const ComputerUseStatusInput = Schema.Struct({});
export type ComputerUseStatusInput = typeof ComputerUseStatusInput.Type;

export const ComputerUseStatus = Schema.Struct({
  /** Computer Use runs only on a Mac. */
  supported: Schema.Boolean,
  /** Cua Driver is in Applications. Null from servers older than Cua Driver. */
  installed: Schema.NullOr(Schema.Boolean).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
  /** Cua Driver's own grants. Null when it is not installed or could not answer. */
  accessibility: Schema.NullOr(Schema.Boolean),
  screenRecording: Schema.NullOr(Schema.Boolean),
});
export type ComputerUseStatus = typeof ComputerUseStatus.Type;

export const ComputerUseInstallInput = Schema.Struct({});
export type ComputerUseInstallInput = typeof ComputerUseInstallInput.Type;

export const ComputerUseAllowInput = Schema.Struct({});
export type ComputerUseAllowInput = typeof ComputerUseAllowInput.Type;

export const ComputerUseCheckInput = Schema.Struct({});
export type ComputerUseCheckInput = typeof ComputerUseCheckInput.Type;
