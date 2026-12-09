import * as Schema from "effect/Schema";
import * as Rpc from "effect/rpc/Rpc";

import { EnvironmentAuthorizationError } from "./auth.ts";
import { BotId, IsoDateTime } from "./baseSchemas.ts";
import { BotError } from "./bot.ts";

export const BOT_SECRET_NAME_MAX_LENGTH = 64;
export const BOT_SECRET_VALUE_MAX_LENGTH = 8_000;
export const BOT_SECRETS_MAX_COUNT = 32;

// Names the agent's own CLI or its shell read: a bot's secret must not change how they run.
const RESERVED_NAMES = new Set([
  "PATH",
  "HOME",
  "USER",
  "SHELL",
  "PWD",
  "OLDPWD",
  "TMPDIR",
  "TERM",
  "LANG",
  "IFS",
  "HTTP_PROXY",
  "HTTPS_PROXY",
  "ALL_PROXY",
  "NO_PROXY",
]);
const RESERVED_PREFIXES = ["LD_", "DYLD_", "NODE_", "BASH_", "ANTHROPIC_", "CLAUDE_", "T3_"];

/** Why `name` cannot name a bot secret, or null. Secrets are environment variables. */
export function botSecretNameProblem(name: string): string | null {
  if (name.length === 0) return "A secret needs a name.";
  if (name.length > BOT_SECRET_NAME_MAX_LENGTH)
    return `A secret name has at most ${BOT_SECRET_NAME_MAX_LENGTH} characters.`;
  if (!/^[A-Z][A-Z0-9_]*$/.test(name))
    return "A secret name is an environment variable name in capitals: letters, digits and underscores, starting with a letter, like GITHUB_TOKEN.";
  const prefix = RESERVED_PREFIXES.find((candidate) => name.startsWith(candidate));
  if (RESERVED_NAMES.has(name) || prefix !== undefined)
    return `${name} is used by the agent or its shell. Pick another name${prefix === undefined ? "" : ` that does not start with ${prefix}`}.`;
  return null;
}

/** A secret as clients see it. Values are write-only and never leave the server this way. */
export const BotSecretSummary = Schema.Struct({
  name: Schema.String,
  updatedAt: IsoDateTime,
});
export type BotSecretSummary = typeof BotSecretSummary.Type;

export const BotSecretListInput = Schema.Struct({ botId: BotId });
export type BotSecretListInput = typeof BotSecretListInput.Type;

export const BotSecretListResult = Schema.Struct({ secrets: Schema.Array(BotSecretSummary) });
export type BotSecretListResult = typeof BotSecretListResult.Type;

/** Adds or replaces one secret. The name is checked in the service for a clear refusal. */
export const BotSecretSetInput = Schema.Struct({
  botId: BotId,
  name: Schema.String.check(Schema.isMaxLength(BOT_SECRET_NAME_MAX_LENGTH)),
  value: Schema.String.check(Schema.isMaxLength(BOT_SECRET_VALUE_MAX_LENGTH)),
});
export type BotSecretSetInput = typeof BotSecretSetInput.Type;

export const BotSecretDeleteInput = Schema.Struct({ botId: BotId, name: Schema.String });
export type BotSecretDeleteInput = typeof BotSecretDeleteInput.Type;

export const BOT_SECRET_WS_METHODS = {
  list: "botSecrets.list",
  set: "botSecrets.set",
  delete: "botSecrets.delete",
} as const;

const RpcError = Schema.Union([BotError, EnvironmentAuthorizationError]);

export const BotSecretRpcs = [
  Rpc.make(BOT_SECRET_WS_METHODS.list, {
    payload: BotSecretListInput,
    success: BotSecretListResult,
    error: RpcError,
  }),
  Rpc.make(BOT_SECRET_WS_METHODS.set, {
    payload: BotSecretSetInput,
    success: BotSecretListResult,
    error: RpcError,
  }),
  Rpc.make(BOT_SECRET_WS_METHODS.delete, {
    payload: BotSecretDeleteInput,
    success: BotSecretListResult,
    error: RpcError,
  }),
] as const;
