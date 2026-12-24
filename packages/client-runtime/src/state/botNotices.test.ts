import { describe, expect, it } from "@effect/vitest";
import {
  BotId,
  EnvironmentId,
  RunId,
  RuntimeRequestId,
  ThreadId,
} from "@t3tools/contracts/baseSchemas";
import type { Bot, BotAnswerOkInput, BotOkCard } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as AtomRegistry from "effect/reactivity/AtomRegistry";
import * as Effect from "effect/Effect";
import * as Equal from "effect/Equal";
import { mSource } from "gt-i18n";

import { createBotNotices } from "./botNotices.ts";
import type { RespondToThreadUserInputInput } from "../operations/commands.ts";
import type { EnvironmentBot } from "./bots.ts";
import type { EnvironmentThreadShell } from "./models.ts";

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
  const cardsAtom = Atom.make<ReadonlyArray<Pick<BotOkCard, "id" | "status">>>([]).pipe(
    Atom.keepAlive,
  );
  const onScreenAtom = Atom.make<ScopedThreadRef | null>(null).pipe(Atom.keepAlive);
  const mailShellAtom = Atom.make<EnvironmentThreadShell | null>(null).pipe(Atom.keepAlive);
  const mayAnswerAtom = Atom.make(true).pipe(Atom.keepAlive);
  const answered: BotAnswerOkInput[] = [];
  const typed: RespondToThreadUserInputInput[] = [];
  const refused = { label: "unused", run: () => Effect.die("unused") };
  const permissionAtom = () => mayAnswerAtom;
  const notices = createBotNotices({
    registry,
    environmentBotsAtom: botsAtom,
    threadShellAtom: ({ threadId }) =>
      threadId === "thread-mail" ? mailShellAtom : Atom.make(null),
    okCardsAtom: () =>
      Atom.make((get) => AsyncResult.success({ cards: get(cardsAtom) as BotOkCard[] })),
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
      respondToUserInput: {
        label: "typed",
        run: (_registry, { input }) => Effect.sync(() => typed.push(input)),
      },
    },
    messages: () => mSource,
    formatTime: (at) => at,
    isAppActive: () => true,
    isOnScreen: (ref) => Equal.equals(registry.get(onScreenAtom), ref),
    subscribeOnScreen: (listener) => registry.subscribe(onScreenAtom, listener),
  });
  notices.install();
  const news = entry("news", {
    notice: { at: "2026-12-12T12:01:00.000Z", notice: { _tag: "waited" } },
  });
  return {
    registry,
    botsAtom,
    cardsAtom,
    onScreenAtom,
    mailShellAtom,
    mayAnswerAtom,
    entry,
    news,
    notices,
    answered,
    typed,
  };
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

  it("closes an answered card while another one in the same chat waits", () => {
    const { registry, botsAtom, cardsAtom, entry, notices } = setup();
    const shown = () => registry.get(notices.noticeAtom)?.ask;
    registry.set(cardsAtom, [{ id: "ok-1", status: "pending" }]);
    registry.set(botsAtom, [entry("mail", asksOk("ok-1"))]);
    registry.set(botsAtom, [entry("mail", { ...asksOk("ok-2"), pendingOks: 2 })]);
    expect(shown()).toMatchObject({ cardId: "ok-1" });
    registry.set(cardsAtom, [
      { id: "ok-1", status: "declined" },
      { id: "ok-2", status: "pending" },
    ]);
    expect(shown()).toMatchObject({ cardId: "ok-2" });
  });

  it("lets a request time out when its session is unknown, and opening the session closes it", () => {
    const { registry, botsAtom, onScreenAtom, entry, notices } = setup();
    const session = { environmentId: EnvironmentId.make("desk"), threadId: ThreadId.make("fix") };
    const run = { runId: RunId.make("r1"), at: "2026-12-12T12:00:00.000Z" };
    registry.set(botsAtom, [entry("mail", { recentRuns: [{ ...run, outcome: "running" }] })]);
    registry.set(botsAtom, [
      entry("mail", {
        recentRuns: [
          {
            ...run,
            outcome: "replied",
            notice: { _tag: "needs_you", ...session, title: "Fix login", request: "question" },
          },
        ],
      }),
    ]);
    expect(registry.get(notices.noticeAtom)).toMatchObject({ needsYou: true, stays: false });
    registry.set(onScreenAtom, session);
    expect(registry.get(notices.noticeAtom)).toBeNull();
  });

  it("fills in what a bot's own chat asks when that and the right to answer come later", async () => {
    const { registry, botsAtom, mailShellAtom, mayAnswerAtom, entry, notices, typed } = setup();
    const shell = (hasPendingUserInput: boolean) =>
      ({
        hasPendingApprovals: false,
        hasPendingUserInput,
        runtime: null,
        archivedAt: null,
        latestRun: null,
      }) as unknown as EnvironmentThreadShell;
    const asking = (freeText: boolean) => ({
      pendingOks: 1,
      asking: {
        at: "2026-12-12T12:00:00.000Z",
        notice: {
          _tag: "needs_you" as const,
          threadId: ThreadId.make("thread-mail"),
          title: "mail",
          request: "question" as const,
          requestId: RuntimeRequestId.make("request"),
          detail: "Which folder?",
          questionId: "folder",
          choices: ["Inbox", "Archive"],
          freeText,
        },
      },
    });
    registry.set(mayAnswerAtom, false);
    registry.set(mailShellAtom, shell(false));
    registry.set(mailShellAtom, shell(true));
    const raised = registry.get(notices.noticeAtom)!;
    expect(raised).toMatchObject({ detail: null, ask: null, stays: true });

    registry.set(botsAtom, [entry("mail", asking(false))]);
    expect(registry.get(notices.noticeAtom)).toMatchObject({ detail: "Which folder?", ask: null });
    registry.set(mayAnswerAtom, true);
    expect(registry.get(notices.noticeAtom)).toMatchObject({
      id: raised.id,
      ask: { choices: ["Inbox", "Archive"] },
    });

    expect(await notices.answerInWords(raised, "Receipts")).toBe(false);
    registry.set(botsAtom, [entry("mail", asking(true))]);
    expect(await notices.answerInWords(raised, "Receipts")).toBe(true);
    expect(typed).toEqual([
      { threadId: "thread-mail", requestId: "request", answers: { folder: "Receipts" } },
    ]);

    registry.set(mailShellAtom, shell(false));
    expect(registry.get(notices.noticeAtom)).toBeNull();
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
