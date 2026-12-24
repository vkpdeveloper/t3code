import { describe, expect, it } from "@effect/vitest";
import { BotId, EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotAnswerOkInput } from "@t3tools/contracts/bot";
import * as Atom from "effect/reactivity/Atom";
import * as AtomRegistry from "effect/reactivity/AtomRegistry";
import * as Effect from "effect/Effect";
import { mSource } from "gt-i18n";

import { createBotNotices } from "./botNotices.ts";
import type { EnvironmentBot } from "./bots.ts";

const environmentId = EnvironmentId.make("laptop");

const asksOk = (cardId: string): Partial<Bot> => ({
  pendingOks: 1,
  notice: {
    at: `2026-12-12T12:00:00.000Z#${cardId}`,
    notice: {
      _tag: "needs_you",
      threadId: ThreadId.make("thread-mail"),
      title: "Post the summary",
      request: "card",
      cardId,
    },
  },
});

function setup() {
  const registry = AtomRegistry.make();
  const entry = (id: string, overrides: Partial<Bot> = {}) =>
    ({
      environmentId,
      bot: {
        id: BotId.make(id),
        name: id,
        pet: "cat",
        threadId: ThreadId.make(`thread-${id}`),
        recentRuns: [],
        muted: false,
        quietHours: null,
        ...overrides,
      },
    }) as unknown as EnvironmentBot;
  const botsAtom = Atom.make<ReadonlyArray<EnvironmentBot>>([entry("mail"), entry("news")]).pipe(
    Atom.keepAlive,
  );
  const answered: BotAnswerOkInput[] = [];
  const refused = { label: "unused", run: () => Effect.die("unused") };
  const permissionAtom = () => Atom.make(true);
  const notices = createBotNotices({
    registry,
    environmentBotsAtom: botsAtom,
    threadShellAtom: () => Atom.make(null),
    serverConfigAtom: () => Atom.make(null),
    connectionPhaseAtom: () => Atom.make("connected" as const),
    shellStatusAtom: () => Atom.make("live" as const),
    commands: {
      answerBotOk: {
        label: "answer",
        run: (_registry, { input }) =>
          input.cardId === "taken" ? Effect.fail("taken") : Effect.sync(() => answered.push(input)),
        permissionAtom,
      },
      retryBotRun: { ...refused, permissionAtom },
      respondToApproval: refused,
      respondToUserInput: refused,
    },
    messages: () => mSource,
    formatTime: (at) => at,
    isAppActive: () => true,
    isOnScreen: () => false,
    subscribeOnScreen: () => () => {},
  });
  notices.install();
  const news = entry("news", {
    notice: { at: "2026-12-12T12:01:00.000Z", notice: { _tag: "waited" } },
  });
  return { registry, botsAtom, entry, news, notices, answered };
}

describe("createBotNotices", () => {
  it("keeps a card that asks until it is answered elsewhere, then shows what waited", () => {
    const { registry, botsAtom, entry, news, notices } = setup();
    registry.set(botsAtom, [entry("mail", asksOk("ok-1")), entry("news")]);
    expect(registry.get(notices.noticeAtom)).toMatchObject({ name: "mail", stays: true });
    registry.set(botsAtom, [entry("mail", asksOk("ok-1")), news]);
    expect(registry.get(notices.noticeAtom)?.name).toBe("mail");
    registry.set(botsAtom, [entry("mail"), news]);
    expect(registry.get(notices.noticeAtom)).toMatchObject({ name: "news", stays: false });
  });

  it("closes a card its button answered and leaves one the server refused", async () => {
    const { registry, botsAtom, entry, notices, answered } = setup();
    registry.set(botsAtom, [entry("mail", asksOk("taken")), entry("news")]);
    const refused = registry.get(notices.noticeAtom)!;
    expect(await notices.answer(refused, { approve: true })).toBe(false);
    expect(registry.get(notices.noticeAtom)).toBe(refused);

    notices.close(refused.id);
    registry.set(botsAtom, [entry("mail", asksOk("ok-2")), entry("news")]);
    expect(await notices.answer(registry.get(notices.noticeAtom)!, { approve: false })).toBe(true);
    expect(answered).toEqual([{ botId: "mail", cardId: "ok-2", approve: false }]);
    expect(registry.get(notices.noticeAtom)).toBeNull();
  });
});
