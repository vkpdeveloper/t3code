import type { BotId } from "@t3tools/contracts/baseSchemas";
import { BotError } from "@t3tools/contracts/bot";
import {
  BOT_SECRET_VALUE_MAX_LENGTH,
  BOT_SECRETS_MAX_COUNT,
  type BotSecretDeleteInput,
  type BotSecretListResult,
  type BotSecretSetInput,
  botSecretNameProblem,
} from "@t3tools/contracts/botSecrets";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";

import * as ServerSecretStore from "../auth/ServerSecretStore.ts";
import * as ServerConfig from "../config.ts";
import * as BotStore from "./BotStore.ts";

/**
 * A bot's secrets, kept in the server's secret store like its other credentials: one entry with
 * every value, and one owner-only env file the bot's commands can source. Values never reach
 * SQLite, the bot's folder, clients or logs; only names and times leave this service.
 */

const StoredSecrets = Schema.fromJsonString(
  Schema.Record(Schema.String, Schema.Struct({ value: Schema.String, updatedAt: Schema.String })),
);
type StoredSecrets = typeof StoredSecrets.Type;
const decodeStored = Schema.decodeUnknownOption(StoredSecrets);
const encodeStored = Schema.encodeSync(StoredSecrets);

const valuesEntry = (botId: BotId) => `bot-secrets-${botId}`;
const envFileEntry = (botId: BotId) => `bot-env-${botId}`;

// Single quotes keep every byte literal; a quote inside closes, escapes and reopens.
const shellQuote = (value: string) => `'${value.replaceAll("'", `'\\''`)}'`;

/** The lines a POSIX shell sources to set the secrets. */
const botSecretsEnvFile = (secrets: Readonly<Record<string, string>>) =>
  Object.entries(secrets)
    .map(([name, value]) => `export ${name}=${shellQuote(value)}\n`)
    .join("");

const botError = (message: string, botId: BotId, cause?: unknown) =>
  new BotError({ message, botId, ...(cause === undefined ? {} : { cause }) });

export class BotSecrets extends Context.Service<
  BotSecrets,
  {
    readonly list: (botId: BotId) => Effect.Effect<BotSecretListResult, BotError>;
    readonly set: (input: BotSecretSetInput) => Effect.Effect<BotSecretListResult, BotError>;
    readonly delete: (input: BotSecretDeleteInput) => Effect.Effect<BotSecretListResult, BotError>;
    /** Deletes every secret of a bot that is gone or going. */
    readonly removeAll: (botId: BotId) => Effect.Effect<void, BotError>;
    /** The values by name, for the bot's session environment. */
    readonly env: (botId: BotId) => Effect.Effect<Record<string, string>, BotError>;
    /** The owner-only file that sets them, for agents whose commands do not get them. */
    readonly envFile: (botId: BotId) => string;
  }
>()("t3/bots/BotSecrets") {}

const make = Effect.gen(function* () {
  const store = yield* ServerSecretStore.ServerSecretStore;
  const bots = yield* BotStore.BotStore;
  const config = yield* ServerConfig.ServerConfig;
  const path = yield* Path.Path;
  // Writes read, change and rewrite one entry; one at a time so none is lost.
  const lock = yield* Semaphore.make(1);

  const envFile = (botId: BotId) => path.join(config.secretsDir, `${envFileEntry(botId)}.bin`);

  const read = (botId: BotId) =>
    store.get(valuesEntry(botId)).pipe(
      Effect.map((bytes) =>
        Option.isNone(bytes)
          ? {}
          : Option.getOrElse(decodeStored(new TextDecoder().decode(bytes.value)), () => ({})),
      ),
      Effect.mapError((cause) => botError("Could not read the bot's secrets.", botId, cause)),
    );

  const summaries = (secrets: StoredSecrets): BotSecretListResult => ({
    secrets: Object.entries(secrets)
      .map(([name, secret]) => ({ name, updatedAt: secret.updatedAt }))
      .toSorted((left, right) => left.name.localeCompare(right.name)),
  });

  const write = Effect.fnUntraced(function* (botId: BotId, secrets: StoredSecrets) {
    const values = Object.fromEntries(
      Object.entries(secrets).map(([name, secret]) => [name, secret.value]),
    );
    yield* store
      .set(valuesEntry(botId), new TextEncoder().encode(encodeStored(secrets)))
      .pipe(Effect.mapError((cause) => botError("Could not save the secret.", botId, cause)));
    yield* store
      .set(envFileEntry(botId), new TextEncoder().encode(botSecretsEnvFile(values)))
      .pipe(
        Effect.mapError((cause) => botError("Could not write the bot's env file.", botId, cause)),
      );
  });

  const requireBot = (botId: BotId) =>
    bots.get(botId).pipe(
      Effect.filterOrFail(
        (bot) => bot !== null,
        () => botError("That bot no longer exists.", botId),
      ),
    );

  const list: BotSecrets["Service"]["list"] = Effect.fn("BotSecrets.list")(function* (botId) {
    yield* requireBot(botId);
    return summaries(yield* read(botId));
  });

  const set: BotSecrets["Service"]["set"] = Effect.fn("BotSecrets.set")(function* (input) {
    yield* Effect.annotateCurrentSpan({ "bot.id": input.botId });
    const problem = botSecretNameProblem(input.name);
    if (problem !== null) return yield* botError(problem, input.botId);
    if (input.value.trim() === "") return yield* botError("A secret needs a value.", input.botId);
    if (input.value.length > BOT_SECRET_VALUE_MAX_LENGTH)
      return yield* botError(
        `A secret's value has at most ${BOT_SECRET_VALUE_MAX_LENGTH} characters.`,
        input.botId,
      );
    yield* requireBot(input.botId);
    return yield* lock.withPermits(1)(
      Effect.gen(function* () {
        const current = yield* read(input.botId);
        if (
          !Object.hasOwn(current, input.name) &&
          Object.keys(current).length >= BOT_SECRETS_MAX_COUNT
        ) {
          return yield* botError(
            `A bot holds at most ${BOT_SECRETS_MAX_COUNT} secrets. Delete one first.`,
            input.botId,
          );
        }
        const next = {
          ...current,
          [input.name]: { value: input.value, updatedAt: DateTime.formatIso(yield* DateTime.now) },
        };
        yield* write(input.botId, next);
        return summaries(next);
      }),
    );
  });

  const remove: BotSecrets["Service"]["delete"] = Effect.fn("BotSecrets.delete")(function* (input) {
    yield* requireBot(input.botId);
    return yield* lock.withPermits(1)(
      Effect.gen(function* () {
        const current = yield* read(input.botId);
        if (!Object.hasOwn(current, input.name)) return summaries(current);
        const { [input.name]: _removed, ...next } = current;
        yield* write(input.botId, next);
        return summaries(next);
      }),
    );
  });

  const removeAll: BotSecrets["Service"]["removeAll"] = Effect.fn("BotSecrets.removeAll")(
    function* (botId) {
      yield* lock
        .withPermits(1)(
          Effect.forEach([valuesEntry(botId), envFileEntry(botId)], (name) => store.remove(name), {
            discard: true,
          }),
        )
        .pipe(
          Effect.mapError((cause) => botError("Could not delete the bot's secrets.", botId, cause)),
        );
    },
  );

  const env: BotSecrets["Service"]["env"] = Effect.fn("BotSecrets.env")(function* (botId) {
    const secrets = yield* read(botId);
    return Object.fromEntries(
      Object.entries(secrets).map(([name, secret]) => [name, secret.value]),
    );
  });

  return BotSecrets.of({ list, set, delete: remove, removeAll, env, envFile });
});

export const layer = Layer.effect(BotSecrets, make);
