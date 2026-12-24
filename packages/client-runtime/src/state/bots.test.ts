import { describe, expect, it, vi } from "@effect/vitest";
import { BotId, EnvironmentId, ProjectId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotListResult, BotLiveResult } from "@t3tools/contracts/bot";
import { BotPetId } from "@t3tools/contracts/botPets";
import { ProviderInstanceId } from "@t3tools/contracts/providerInstance";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as AtomRegistry from "effect/reactivity/AtomRegistry";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";

import type { ConnectionCatalogEntry } from "../connection/catalog.ts";
import { PrimaryConnectionTarget } from "../connection/model.ts";
import { createEnvironmentBotAtoms, environmentBotKey, type EnvironmentBot } from "./bots.ts";
import { createBotStatusAtoms } from "./botStatus.ts";
import type { EnvironmentCatalogState } from "./connections.ts";
import { threadKey } from "./entities.ts";
import type { EnvironmentThreadShell } from "./models.ts";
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
    quietHours: null,
    reasoningLimit: "xhigh",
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
  const liveState = Atom.make<AsyncResult.AsyncResult<BotLiveResult>>(AsyncResult.initial());
  const atoms = createEnvironmentBotAtoms(
    Atom.runtime(Layer.succeed(EnvironmentQueryStore, store)),
    {
      catalogValueAtom: Atom.make(catalog()),
      botsEnabledAtom: () => Atom.make(true),
      botsLive: () => live,
      botReactions: () => Atom.make(AsyncResult.success([])),
      botLive: () => liveState,
      botHiddenRuns: () => Atom.make(AsyncResult.initial()),
    },
  );
  const registry = AtomRegistry.make();
  return { atoms, live, liveState, registry, records };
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

  it("names the chat a waiting message follows once the live list has the clear", () => {
    const scout = bot("a", "Scout");
    const { atoms, live, registry } = setup({ bots: [scout] });
    const target = atoms.chatAfterClearAtom(threadKey({ environmentId, threadId: scout.threadId }));
    const release = registry.mount(target);
    expect(registry.get(target)).toBe("unknown");

    // The clear's new list can come after the thread is gone.
    registry.set(live, AsyncResult.success({ bots: [scout] }));
    expect(registry.get(target)).toBe("unknown");

    const newChat = ThreadId.make("new-chat");
    const cleared = { ...scout, threadId: newChat, formerThreadId: scout.threadId };
    registry.set(live, AsyncResult.success({ bots: [cleared] }));
    expect(registry.get(target)).toBe(newChat);

    registry.set(live, AsyncResult.success({ bots: [] }));
    expect(registry.get(target)).toBeNull();
    release();
  });

  it("lays a session's live step over its bot alone, and saves nothing for it", () => {
    const scout = {
      ...bot("a", "Scout"),
      sessions: [
        {
          threadId: ThreadId.make("session-1"),
          projectId: ProjectId.make("bots"),
          title: "Fix the build",
          startedAt: "2026-12-09T10:00:00.000Z",
          watching: true,
          startedByBot: true,
          goal: null,
          followUpsToday: 0,
        },
      ],
    };
    const { atoms, live, liveState, registry, records } = setup(null);
    const release = registry.mount(atoms.environmentBotsAtom);
    registry.set(live, AsyncResult.success({ bots: [scout, bot("bb", "Pip")] }));
    const [scoutBefore, pipBefore] = registry.get(atoms.environmentBotsAtom);
    const saved = records.get(`${environmentId}:bots:list`);
    records.clear();

    registry.set(
      liveState,
      AsyncResult.success({
        bots: [],
        sessions: [{ threadId: ThreadId.make("session-1"), activity: "building" }],
      }),
    );
    const [scoutAfter, pipAfter] = registry.get(atoms.environmentBotsAtom);
    expect(scoutAfter!.bot.sessions?.[0]?.activity).toBe("building");
    expect(scoutAfter).not.toBe(scoutBefore);
    expect(pipAfter).toBe(pipBefore);
    // A reconnect resends the same list, which is already saved.
    registry.set(live, AsyncResult.success({ bots: [{ ...scout }, bot("bb", "Pip")] }));
    registry.get(atoms.environmentBotsAtom);
    expect(saved).toContain("Scout");
    expect(records.size).toBe(0);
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

describe("bot status across bots", () => {
  const linked = EnvironmentId.make("desktop");
  const idle = {
    hasPendingApprovals: false,
    hasPendingUserInput: false,
    runtime: null,
    latestRun: null,
    lastVisitedAt: "2026-12-09T10:00:00.000Z",
    updatedAt: "2026-12-09T10:00:00.000Z",
    title: "Thread",
  };
  const setupStatus = (bots: ReadonlyArray<Bot>) => {
    const entries = Atom.make<ReadonlyArray<EnvironmentBot>>(
      bots.map((entry) => ({ environmentId, bot: entry })),
    );
    const shells = Atom.family((_key: string) =>
      Atom.make(idle as never as EnvironmentThreadShell),
    );
    const shellAtom = (ref: { readonly environmentId: string; readonly threadId: string }) =>
      shells(`${ref.environmentId}/${ref.threadId}`);
    const phase = Atom.make<"connected" | "reconnecting">("connected");
    const atoms = createBotStatusAtoms({
      environmentBotsAtom: entries,
      threadShellAtom: shellAtom,
      connectionStateAtom: () => phase,
    });
    return { atoms, phase, shellAtom, registry: AtomRegistry.make() };
  };
  const key = (id: string) => environmentBotKey(environmentId, BotId.make(id));

  it("puts a bot first when its session on a linked machine waits on the user", () => {
    const pip: Bot = {
      ...bot("bb", "Pip"),
      sessions: [
        {
          threadId: ThreadId.make("remote"),
          projectId: ProjectId.make("bots"),
          title: "Remote",
          startedAt: "2026-12-09T09:00:00.000Z",
          watching: true,
          startedByBot: true,
          goal: null,
          followUpsToday: 0,
          environmentId: linked,
        },
      ],
    };
    const { atoms, shellAtom, registry } = setupStatus([bot("a", "Scout"), pip]);
    const release = registry.mount(atoms.orderedKeysAtom);
    const releaseTotals = registry.mount(atoms.totalsAtom);
    expect(registry.get(atoms.orderedKeysAtom)).toEqual([key("a"), key("bb")]);
    const scoutBefore = registry.get(atoms.statusAtom(key("a")));

    registry.set(shellAtom({ environmentId: linked, threadId: "remote" }), {
      ...idle,
      hasPendingApprovals: true,
    } as never);

    expect(registry.get(atoms.statusAtom(key("bb")))).toEqual({
      kind: "needs-you",
      oks: 0,
      sessions: [{ environmentId: linked, threadId: "remote" }],
    });
    expect(registry.get(atoms.orderedKeysAtom)).toEqual([key("bb"), key("a")]);
    expect(registry.get(atoms.totalsAtom)).toEqual({ needsYou: 1, unread: 0 });
    expect(registry.get(atoms.statusAtom(key("a")))).toBe(scoutBefore);
    release();
    releaseTotals();
  });

  it("calls a bot offline only once its machine stays away", () => {
    vi.useFakeTimers();
    try {
      const { atoms, phase, registry } = setupStatus([bot("a", "Scout")]);
      const release = registry.mount(atoms.statusAtom(key("a")));
      const kind = () => registry.get(atoms.statusAtom(key("a"))).kind;
      registry.set(phase, "reconnecting");
      expect(kind()).toBe("ready");
      registry.set(phase, "connected");
      vi.advanceTimersByTime(60_000);
      expect(kind()).toBe("ready");
      registry.set(phase, "reconnecting");
      vi.advanceTimersByTime(60_000);
      expect(kind()).toBe("offline");
      registry.set(phase, "connected");
      expect(kind()).toBe("ready");
      release();
    } finally {
      vi.useRealTimers();
    }
  });
});
