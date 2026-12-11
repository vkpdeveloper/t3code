import { describe, expect, it } from "@effect/vitest";
import {
  type Bot,
  BotId,
  type BotListResult,
  BotPetId,
  EnvironmentId,
  ProjectId,
  ProviderInstanceId,
  ThreadId,
} from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import { AsyncResult, Atom, AtomRegistry } from "effect/reactivity";

import type { ConnectionCatalogEntry } from "../connection/catalog.ts";
import { PrimaryConnectionTarget } from "../connection/model.ts";
import { createEnvironmentBotAtoms } from "./bots.ts";
import type { EnvironmentCatalogState } from "./connections.ts";
import { EnvironmentQueryStore } from "./queryPersistence.ts";

const environmentId = EnvironmentId.make("laptop");

function bot(id: string, name: string): Bot {
  return {
    id: BotId.make(id),
    name,
    pet: BotPetId.make("cat"),
    instructions: "",
    antiJobs: "",
    threadId: ThreadId.make(`thread-${id}`),
    projectId: ProjectId.make("bots"),
    folder: `/bots/${id}`,
    modelSelection: { instanceId: ProviderInstanceId.make("codex"), model: "gpt" },
    routineModelSelection: null,
    dailyRunCap: null,
    paused: false,
    muted: false,
    rememberWholeConversation: false,
    watchAll: "off",
    voice: null,
    morningBrief: null,
    createdAt: `2026-12-0${id.length}T10:00:00.000Z`,
    updatedAt: "2026-12-09T10:00:00.000Z",
    recentRuns: [],
  };
}

function catalog(): EnvironmentCatalogState {
  const entry: ConnectionCatalogEntry = {
    target: new PrimaryConnectionTarget({
      environmentId,
      label: "Laptop",
      httpBaseUrl: "https://example.test",
      wsBaseUrl: "wss://example.test",
    }),
    enabled: true,
    profile: Option.none(),
  };
  return { isReady: true, entries: new Map([[environmentId, entry]]) };
}

function setup(cached: BotListResult | null) {
  const records = new Map<string, string>();
  const store = {
    load: (target: EnvironmentId, key: string) =>
      Effect.sync(() => Option.fromUndefinedOr(records.get(`${target}:${key}`))),
    save: (target: EnvironmentId, key: string, payload: string) =>
      Effect.sync(() => {
        records.set(`${target}:${key}`, payload);
      }),
  };
  // The wire form of a bot list is plain JSON.
  if (cached !== null) records.set(`${environmentId}:bots:list`, JSON.stringify(cached));
  const live = Atom.make<AsyncResult.AsyncResult<BotListResult>>(AsyncResult.initial());
  const atoms = createEnvironmentBotAtoms(
    Atom.runtime(Layer.succeed(EnvironmentQueryStore, store)),
    {
      catalogValueAtom: Atom.make(catalog()),
      botsEnabledAtom: () => Atom.make(true),
      botsLive: () => live,
      botReactions: () => Atom.make(AsyncResult.success([])),
    },
  );
  const registry = AtomRegistry.make();
  return { atoms, live, registry, records };
}

describe("bots across environments", () => {
  it("draws the last list the machine sent before it connects, then follows the live list", () => {
    const scout = bot("a", "Scout");
    const { atoms, live, registry } = setup({ bots: [scout] });
    const release = registry.mount(atoms.environmentBotsAtom);

    expect(registry.get(atoms.environmentBotsAtom).map((entry) => entry.bot.name)).toEqual([
      "Scout",
    ]);

    const before = registry.get(atoms.botAtom(registry.get(atoms.botKeysAtom)[0]!));
    registry.set(live, AsyncResult.success({ bots: [{ ...scout }, bot("bb", "Pip")] }));
    const after = registry.get(atoms.environmentBotsAtom);
    expect(after.map((entry) => entry.bot.name)).toEqual(["Scout", "Pip"]);
    // An unchanged bot keeps its entry, so only views of the bot that changed re-render.
    expect(after[0]).toBe(before);
    release();
  });

  it("saves what the machine sends for the next launch", () => {
    const { atoms, live, registry, records } = setup(null);
    const release = registry.mount(atoms.environmentBotsAtom);
    registry.set(live, AsyncResult.success({ bots: [bot("a", "Scout")] }));
    registry.get(atoms.environmentBotsAtom);
    expect(records.get(`${environmentId}:bots:list`)).toContain("Scout");
    release();
  });
});
