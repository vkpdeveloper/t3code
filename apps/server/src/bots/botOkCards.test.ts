import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import { BotId, ProjectId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Schema from "effect/Schema";

import * as ServerConfig from "../config.ts";
import * as SqlitePersistence from "../persistence/Sqlite.ts";
import { wasDeclined } from "./botOkCards.ts";
import * as BotStore from "./BotStore.ts";

const layer = BotStore.layer.pipe(
  Layer.provideMerge(
    Layer.mergeAll(
      SqlitePersistence.layerMemory,
      ServerConfig.layerTest(process.cwd(), { prefix: "bot-ok-cards-test-" }),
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

it.layer(layer)("bot OK cards", (it) => {
  it.effect("a card is answered once, and a failed approval can be answered again", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("approver");
      const card = yield* store.insertOkCard({
        botId: bot.id,
        threadId: bot.threadId,
        title: "Merge PR #42",
        routine: { prompt: "Check my PRs", timeOfDay: "09:00" },
      });
      expect(card.status).toBe("pending");
      expect((yield* store.get(bot.id))?.pendingOks).toBe(1);

      const approved = yield* store.answerOkCard(bot.id, card.id, "approved");
      expect(approved?.status).toBe("approved");
      expect(approved?.answeredAt).not.toBeNull();
      expect(approved?.routine?.prompt).toBe("Check my PRs");
      expect(yield* store.answerOkCard(bot.id, card.id, "declined")).toBeNull();
      expect((yield* store.get(bot.id))?.pendingOks).toBeUndefined();

      yield* store.reopenOkCard(bot.id, card.id, "approved");
      const [reopened] = yield* store.listOkCards(bot.threadId);
      expect(reopened?.status).toBe("pending");
      expect(reopened?.answeredAt).toBeNull();
    }),
  );

  it.effect("a decline is final and keeps the bot from asking the same thing", () =>
    Effect.gen(function* () {
      const store = yield* BotStore.BotStore;
      const bot = yield* insertBot("decliner");
      const other = yield* insertBot("other");
      const card = yield* store.insertOkCard({
        botId: bot.id,
        threadId: bot.threadId,
        title: "Deploy to prod",
      });
      // Another bot cannot answer this bot's card.
      expect(yield* store.answerOkCard(other.id, card.id, "approved")).toBeNull();

      expect((yield* store.answerOkCard(bot.id, card.id, "declined"))?.status).toBe("declined");
      expect(yield* store.answerOkCard(bot.id, card.id, "approved")).toBeNull();
      yield* store.reopenOkCard(bot.id, card.id, "approved");
      expect((yield* store.listOkCards(bot.threadId))[0]?.status).toBe("declined");

      const declined = yield* store.declinedOkTitles(bot.id, "1970-01-01T00:00:00.000Z");
      expect(declined).toEqual(["Deploy to prod"]);
      expect(wasDeclined("  deploy to   PROD ", declined)).toBe(true);
      expect(wasDeclined("Deploy to staging", declined)).toBe(false);
    }),
  );
});
