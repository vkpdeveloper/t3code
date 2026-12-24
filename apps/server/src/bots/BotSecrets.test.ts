// oxlint-disable-next-line effecttsgo/node-builtin-import -- Sourcing the env file in a real shell is the point of the check.
import * as NodeChildProcess from "node:child_process";

import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import { BotId, ProjectId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { BOT_SECRETS_MAX_COUNT } from "@t3tools/contracts/botSecrets";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Schema from "effect/Schema";

import * as ServerSecretStore from "../auth/ServerSecretStore.ts";
import * as ServerConfig from "../config.ts";
import * as SqlitePersistence from "../persistence/Sqlite.ts";
import * as BotSecrets from "./BotSecrets.ts";
import * as BotStore from "./BotStore.ts";

const layer = BotSecrets.layer.pipe(
  Layer.provideMerge(BotStore.layer),
  Layer.provideMerge(ServerSecretStore.layer),
  Layer.provideMerge(
    Layer.mergeAll(
      SqlitePersistence.layerMemory,
      ServerConfig.layerTest(process.cwd(), { prefix: "bot-secrets-test-" }),
    ),
  ),
  Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
);

const modelSelection = Schema.decodeSync(ModelSelection)({ instanceId: "codex", model: "gpt-5" });

const insertBot = (id: string) =>
  Effect.gen(function* () {
    const store = yield* BotStore.BotStore;
    return yield* store.insert({
      id: BotId.make(id),
      name: id,
      pet: "cat",
      instructions: "Watch the build.",
      antiJobs: "",
      threadId: ThreadId.make(`thread-${id}`),
      projectId: ProjectId.make("project-scratch"),
      modelSelection,
      routineModelSelection: null,
      dailyRunCap: null,
    });
  });

// Quotes, `$` and a newline must reach the command unchanged, and nothing may expand.
const VALUE = "tok'en $HOME `id`\nline two";

it.layer(layer)("BotSecrets", (it) => {
  it.effect("names leave the service; values stay in the env and its owner-only file", () =>
    Effect.gen(function* () {
      const secrets = yield* BotSecrets.BotSecrets;
      const bot = yield* insertBot("bot-values");
      const listed = yield* secrets.set({ botId: bot.id, name: "API_TOKEN", value: VALUE });
      expect(listed.secrets.map((secret) => secret.name)).toEqual(["API_TOKEN"]);
      expect(JSON.stringify(listed)).not.toContain("tok");
      expect(JSON.stringify(yield* secrets.list(bot.id))).not.toContain("tok");
      expect(JSON.stringify(yield* (yield* BotStore.BotStore).get(bot.id))).not.toContain("tok");
      expect(yield* secrets.env(bot.id)).toEqual({ API_TOKEN: VALUE });

      const file = secrets.envFile(bot.id);
      expect(file.includes(bot.id)).toBe(true);
      expect(file.startsWith(bot.folder)).toBe(false);
      const info = yield* (yield* FileSystem.FileSystem).stat(file);
      expect(info.mode & 0o777).toBe(0o600);
      const sourced = NodeChildProcess.execFileSync(
        "sh",
        ["-c", `. "$1" && printf %s "$API_TOKEN"`, "sh", file],
        {
          encoding: "utf8",
        },
      );
      expect(sourced).toBe(VALUE);

      // Replacing keeps one entry; deleting drops it from the file too.
      yield* secrets.set({ botId: bot.id, name: "API_TOKEN", value: "second" });
      expect(yield* secrets.env(bot.id)).toEqual({ API_TOKEN: "second" });
      expect((yield* secrets.delete({ botId: bot.id, name: "API_TOKEN" })).secrets).toEqual([]);
      expect(yield* secrets.env(bot.id)).toEqual({});
      expect(yield* (yield* FileSystem.FileSystem).readFileString(file)).toBe("");
    }),
  );

  it.effect("refuses bad names, empty values and more than the cap", () =>
    Effect.gen(function* () {
      const secrets = yield* BotSecrets.BotSecrets;
      const bot = yield* insertBot("bot-caps");
      const refusal = (name: string, value = "x") =>
        secrets.set({ botId: bot.id, name, value }).pipe(
          Effect.flip,
          Effect.map((error) => error.message),
        );
      expect(yield* refusal("github_token")).toContain("capitals");
      expect(yield* refusal("1TOKEN")).toContain("capitals");
      expect(yield* refusal("PATH")).toContain("used by the agent");
      expect(yield* refusal("ANTHROPIC_API_KEY")).toContain("ANTHROPIC_");
      expect(yield* refusal("TOKEN", "  ")).toContain("value");
      for (let index = 0; index < BOT_SECRETS_MAX_COUNT; index++) {
        yield* secrets.set({ botId: bot.id, name: `TOKEN_${index}`, value: "x" });
      }
      expect(yield* refusal("ONE_MORE")).toContain(`${BOT_SECRETS_MAX_COUNT}`);
      // Replacing one at the cap is still allowed.
      yield* secrets.set({ botId: bot.id, name: "TOKEN_0", value: "y" });
    }),
  );

  it.effect("removeAll deletes the values and the env file", () =>
    Effect.gen(function* () {
      const secrets = yield* BotSecrets.BotSecrets;
      const bot = yield* insertBot("bot-gone");
      yield* secrets.set({ botId: bot.id, name: "API_TOKEN", value: VALUE });
      yield* secrets.removeAll(bot.id);
      expect(yield* secrets.env(bot.id)).toEqual({});
      expect(yield* (yield* FileSystem.FileSystem).exists(secrets.envFile(bot.id))).toBe(false);
    }),
  );
});
