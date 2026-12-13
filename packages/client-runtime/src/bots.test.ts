import {
  BotId,
  EnvironmentId,
  ProjectId,
  ProviderInstanceId,
  RunId,
  ThreadId,
} from "@t3tools/contracts";
import { formatHostedThreadLink, formatThreadLink } from "@t3tools/shared/threadLinks";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import {
  BOT_AWAY_MS,
  BOT_PET_MOMENT_MS,
  botAmbientMotion,
  botAwaySince,
  botAwaySummary,
  botHiddenRuns,
  botPetCareMotion,
  botPetEvents,
  botPetMood,
  botSessionPillsShown,
  placeBotChatSessions,
  playBotPetEvents,
  botUnreadCount,
  resolveBotPetState,
  resolveBotPresence,
  visibleBotTurnItems,
} from "./bots.ts";

const quiet = RunId.make("run-quiet");
const replied = RunId.make("run-replied");
const delegateWake = RunId.make("run-delegate-wake");
const userAsked = RunId.make("run-user-asked");
const recentRuns = [
  { runId: quiet, outcome: "stayed_quiet" as const, at: "2026-12-09T10:00:00.000Z" },
  { runId: replied, outcome: "replied" as const, at: "2026-12-09T11:00:00.000Z" },
];

describe("bot timeline", () => {
  it.each([
    { item: { type: "user_message", runId: replied, scheduledTaskId: "task-1" }, hidden: true },
    { item: { type: "user_message", runId: replied, messageId: "bot-session:1" }, hidden: true },
    {
      item: { type: "user_message", runId: replied, messageId: "message:pr-watch:1" },
      hidden: true,
    },
    // A delegated task's result that woke the bot while nobody watched; only its reply shows.
    { item: { type: "user_message", runId: delegateWake, messageId: "m-2" }, hidden: true },
    { item: { type: "assistant_message", runId: delegateWake }, hidden: false },
    // The same result after a turn the user asked for shows as in any thread.
    { item: { type: "user_message", runId: userAsked, messageId: "m-3" }, hidden: false },
    { item: { type: "user_message", runId: replied }, hidden: false },
    { item: { type: "assistant_message", runId: replied }, hidden: false },
    { item: { type: "assistant_message", runId: quiet }, hidden: true },
  ] as const)("hides wake prompts and quiet runs: $item.type in $item.runId", (row) => {
    const runs = [
      ...recentRuns,
      {
        runId: delegateWake,
        trigger: "task" as const,
        outcome: "replied" as const,
        at: "2026-12-09T11:10:00.000Z",
      },
    ];
    const rows = [{ item: row.item }];
    expect(visibleBotTurnItems(rows, botHiddenRuns({ recentRuns: runs })).length === 0).toBe(
      row.hidden,
    );
  });

  it("keeps a run the user wrote into, even when it ended quiet", () => {
    const typed = {
      item: { type: "user_message", runId: quiet, messageId: "m-4", createdBy: "user" },
    } as const;
    const reply = { item: { type: "assistant_message", runId: quiet } } as const;
    const wake = {
      item: { type: "user_message", runId: quiet, scheduledTaskId: "task-1" },
    } as const;
    expect(visibleBotTurnItems([wake, typed, reply], botHiddenRuns({ recentRuns }))).toEqual([
      typed,
      reply,
    ]);
  });

  it("opens a bot maker's thread on its first question, and leaves other threads alone", () => {
    const brief = {
      item: { type: "user_message", runId: replied, messageId: "bot-maker:1" },
    } as const;
    const question = { item: { type: "assistant_message", runId: replied } } as const;
    expect(visibleBotTurnItems([brief, question], null)).toEqual([question]);
    const plain = [
      { item: { type: "user_message", runId: replied, messageId: "m-1" } } as const,
      question,
    ];
    expect(visibleBotTurnItems(plain, null)).toBe(plain);
  });
});

describe("an unattended run in flight", () => {
  it("shows its live work, and stays out of the unread count until it settles", () => {
    const running = RunId.make("run-running");
    const runs = [
      { runId: running, outcome: "running" as const, at: "2026-12-09T11:45:00.000Z" },
      ...recentRuns,
    ];
    const work = [
      { item: { type: "command_execution", runId: running } },
      { item: { type: "subagent", runId: running } },
    ] as const;
    expect(visibleBotTurnItems(work, botHiddenRuns({ recentRuns: runs }))).toEqual(work);
    // Its turn completed before the bot's run log recorded how it ended.
    expect(
      botUnreadCount({
        recentRuns: runs,
        lastVisitedAt: "2026-12-09T11:30:00.000Z",
        latestRun: { runId: running, status: "completed", completedAt: "2026-12-09T12:00:00.000Z" },
      }),
    ).toBe(0);
  });
});

describe("botUnreadCount", () => {
  it("counts replies since the visit and never quiet runs", () => {
    expect(
      botUnreadCount({ recentRuns, lastVisitedAt: "2026-12-09T09:00:00.000Z", latestRun: null }),
    ).toBe(1);
  });

  it("counts the reply to the user's own message once", () => {
    const own = {
      runId: RunId.make("run-own"),
      status: "completed",
      completedAt: "2026-12-09T12:00:00.000Z",
    };
    expect(
      botUnreadCount({ recentRuns, lastVisitedAt: "2026-12-09T11:30:00.000Z", latestRun: own }),
    ).toBe(1);
    // The latest run was the quiet routine: nothing new.
    expect(
      botUnreadCount({
        recentRuns,
        lastVisitedAt: "2026-12-09T09:00:00.000Z",
        latestRun: { runId: quiet, status: "completed", completedAt: "2026-12-09T10:00:00.000Z" },
      }),
    ).toBe(1);
  });

  it("reads an unattended reply once the visit reaches its run's end", () => {
    // The run's log entry lands a moment after the thread records the run's end.
    const runs = [{ runId: replied, outcome: "replied" as const, at: "2026-12-09T11:00:00.040Z" }];
    const latestRun = {
      runId: replied,
      status: "completed",
      completedAt: "2026-12-09T11:00:00.000Z",
    };
    expect(
      botUnreadCount({ recentRuns: runs, lastVisitedAt: "2026-12-09T11:00:00.000Z", latestRun }),
    ).toBe(0);
    expect(
      botUnreadCount({ recentRuns: runs, lastVisitedAt: "2026-12-09T10:59:00.000Z", latestRun }),
    ).toBe(1);
  });
});

describe("resolveBotPetState", () => {
  const base = {
    status: "ready" as const,
    paused: false,
    unreadCount: 0,
    hovered: false,
    live: null,
    lastActiveAtMs: 0,
    nowMs: 60_000,
  };
  it.each([
    [{ status: "approval" as const, hovered: true }, "needs-you"],
    [{ status: "failed" as const }, "oops"],
    [{ status: "working" as const, live: "reply" as const }, "talking"],
    [{ status: "working" as const, live: "search" as const }, "searching"],
    [{ status: "working" as const, live: "reasoning" as const }, "thinking"],
    [{ status: "working" as const }, "working"],
    [{ hovered: true, unreadCount: 2 }, "greeting"],
    [{ unreadCount: 2 }, "happy"],
    [{ paused: true }, "sleeping"],
    [{ nowMs: 2 * 60 * 60 * 1_000 }, "sleeping"],
    [{}, "idle"],
  ] as const)("%o is %s", (overrides, state) => {
    expect(resolveBotPetState({ ...base, ...overrides })).toBe(state);
  });
});

describe("pet presence", () => {
  const bot = {
    id: BotId.make("bot-1"),
    recentRuns: [],
    paused: false,
    updatedAt: "2026-12-10T10:00:00.000Z",
  };
  const nowMs = Date.parse("2026-12-10T10:05:00.000Z");
  const presence = (overrides: Partial<Parameters<typeof resolveBotPresence>[0]>) =>
    resolveBotPresence({
      bot,
      shell: null,
      lastVisitedAt: null,
      reaction: "happy",
      replying: false,
      nowMs,
      ambient: true,
      ...overrides,
    });

  it("never lets a reaction hide needs-you or oops", () => {
    expect(presence({ sessionsNeedYou: true })).toMatchObject({
      state: "needs-you",
      reacting: false,
      flourish: null,
    });
    const failed = presence({
      shell: {
        hasPendingApprovals: false,
        hasPendingUserInput: false,
        runtime: {
          status: "failed",
          activeRunId: null,
          providerInstanceId: ProviderInstanceId.make("codex"),
          providerName: null,
          lastError: "boom",
          updatedAt: "2026-12-10T10:04:00.000Z",
        },
        latestRun: null,
        updatedAt: "2026-12-10T10:04:00.000Z",
      },
    });
    expect(failed).toMatchObject({ state: "oops", reacting: false, flourish: null });
    expect(presence({}).state).toBe("happy");
  });

  it("plays a reaction over the bot's own reply, which shows again after it", () => {
    const replying = {
      shell: {
        hasPendingApprovals: false,
        hasPendingUserInput: false,
        runtime: {
          status: "running" as const,
          activeRunId: RunId.make("run-1"),
          providerInstanceId: ProviderInstanceId.make("codex"),
          providerName: null,
          lastError: null,
          updatedAt: "2026-12-10T10:04:00.000Z",
        },
        latestRun: null,
        updatedAt: "2026-12-10T10:04:00.000Z",
      },
      replying: true,
    };
    expect(presence({ ...replying, reaction: "calling" })).toMatchObject({
      state: "calling",
      status: "talking",
      reacting: true,
    });
    expect(presence({ ...replying, reaction: null })).toMatchObject({
      state: "talking",
      reacting: false,
      flourish: null,
    });
  });

  it("picks the same flourish anywhere in a minute, and never two minutes running", () => {
    const ambient = (atMs: number) =>
      botAmbientMotion({
        botId: "bot-1",
        status: "working",
        nowMs: atMs,
        localHour: 14,
        workingSinceMs: null,
        waitingOnOthers: false,
        learned: ["zoomies"],
      });
    let previous: string | null = null;
    let played = 0;
    for (let minute = 0; minute < 600; minute += 1) {
      const start = nowMs + minute * 60_000;
      const pick = ambient(start);
      expect(ambient(start + 59_000)).toBe(pick);
      if (pick !== null) {
        expect(previous).toBeNull();
        played += 1;
      }
      previous = pick;
    }
    expect(played).toBeGreaterThan(0);
  });
  it("feeds with a learned eating motion and pets with a happy one, else plays happy", () => {
    const learned = ["backflip", "eating-carrot", "tail-wag"];
    expect(botPetCareMotion("feed", { learned })).toBe("eating-carrot");
    expect(botPetCareMotion("pet", { learned })).toBe("tail-wag");
    expect(botPetCareMotion("pet", { learned, moods: { backflip: ["happy"] } })).toBe("backflip");
    expect(botPetCareMotion("feed", { learned: ["great-leap"] })).toBe("happy");
    expect(botPetCareMotion("pet", { learned: [] })).toBe("happy");
  });
});

describe("while you were away", () => {
  const sinceMs = Date.parse("2026-12-10T08:00:00.000Z");
  const before = "2026-12-10T07:00:00.000Z";
  const at = (minutes: number) =>
    DateTime.formatIso(DateTime.makeUnsafe(sinceMs + minutes * 60_000));
  const session = (id: string) => ({
    threadId: ThreadId.make(id),
    projectId: ProjectId.make("project"),
    title: `Session ${id}`,
    startedAt: before,
    watching: true,
    startedByBot: true,
    goal: null,
    followUpsToday: 0,
  });
  const shell = (status: "completed" | "failed" | "interrupted" | null, completedAt: string) => ({
    title: "",
    hasPendingApprovals: false,
    hasPendingUserInput: false,
    latestRun:
      status === null
        ? null
        : {
            runId: RunId.make("run"),
            status,
            requestedAt: null,
            startedAt: null,
            completedAt,
            assistantMessageId: null,
          },
  });

  it("counts from the user's last visit or message, once they were away long enough", () => {
    const nowMs = sinceMs + BOT_AWAY_MS;
    expect(botAwaySince({ lastVisitedAt: before, lastUserMessageAt: at(0), nowMs })).toBe(sinceMs);
    expect(botAwaySince({ lastVisitedAt: at(1), lastUserMessageAt: null, nowMs })).toBeNull();
    expect(botAwaySince({ lastVisitedAt: null, lastUserMessageAt: undefined, nowMs })).toBeNull();
  });

  it("puts each session in one group, newest first, and leaves out what ended before", () => {
    const summary = botAwaySummary({
      sinceMs,
      sessions: [
        { session: session("old"), shell: shell("completed", before) },
        { session: session("done-1"), shell: shell("completed", at(10)) },
        { session: session("done-2"), shell: shell("completed", at(20)) },
        { session: session("failed"), shell: shell("failed", at(5)) },
        { session: session("stopped"), shell: shell("interrupted", at(5)) },
        {
          session: session("waiting"),
          shell: { ...shell("completed", at(30)), hasPendingApprovals: true },
        },
        { session: session("limit"), shell: shell(null, "") },
        { session: session("unseen"), shell: null },
      ],
      activity: [],
      recentRuns: [
        {
          runId: RunId.make("run-limit"),
          outcome: "replied",
          at: at(40),
          notice: { _tag: "follow_up_limit", threadId: ThreadId.make("limit"), title: "" },
        },
      ],
    });
    const ids = (group: { readonly items: ReadonlyArray<{ readonly threadId: unknown }> }) =>
      group.items.map((item) => item.threadId);
    expect(ids(summary!.waiting)).toEqual(["waiting"]);
    expect(ids(summary!.finished)).toEqual(["done-2", "done-1"]);
    expect(ids(summary!.failed)).toEqual(["failed"]);
    expect(ids(summary!.stuck)).toEqual(["stopped", "limit"]);
  });

  it("counts every action but names each session once", () => {
    const summary = botAwaySummary({
      sinceMs,
      sessions: [{ session: session("a"), shell: null }],
      activity: [
        {
          outcome: "acted",
          action: "follow_up",
          threadId: ThreadId.make("a"),
          startedAt: at(3),
          reason: null,
        },
        {
          outcome: "acted",
          action: "follow_up",
          threadId: ThreadId.make("a"),
          startedAt: at(2),
          reason: null,
        },
        { outcome: "acted", action: "answered", startedAt: at(1), reason: "Approved it." },
        {
          outcome: "acted",
          action: "gave_secret",
          threadId: ThreadId.make("a"),
          startedAt: before,
          reason: null,
        },
      ],
      recentRuns: [],
    });
    expect(summary!.followUps).toEqual({
      count: 2,
      items: [{ threadId: "a", environmentId: undefined, title: "Session a" }],
      more: 0,
    });
    expect(summary!.answered.items).toEqual([{ threadId: null, title: "Approved it." }]);
    expect(summary!.secrets.count).toBe(0);
  });

  it("shows nothing when nothing happened", () => {
    expect(
      botAwaySummary({
        sinceMs,
        sessions: [{ session: session("old"), shell: shell("completed", before) }],
        activity: [],
        recentRuns: [],
      }),
    ).toBeNull();
  });
});

describe("pet reactions", () => {
  const at = (iso: string) => Date.parse(iso);
  const win = { id: "goal:run-1", kind: "win" as const, atMs: at("2026-12-10T10:00:00.000Z") };
  const loss = { id: "session:run-2:failed", kind: "loss" as const, atMs: win.atMs + 60_000 };

  it("plays nothing a client already showed the first time it sees the bot", () => {
    const first = playBotPetEvents(undefined, [win], win.atMs + 1_000);
    expect(first).toEqual({ played: ["goal:run-1"], playing: null });
    expect(playBotPetEvents(first, [win], win.atMs + 2_000)).toBe(first);
  });

  it("plays each new event once, newest first, one at a time", () => {
    const seen = playBotPetEvents(undefined, [], win.atMs - 1_000);
    const playing = playBotPetEvents(seen, [win, loss], loss.atMs);
    expect(playing.playing).toEqual({ kind: "loss", startedAtMs: loss.atMs });
    expect(playBotPetEvents(playing, [win, loss], loss.atMs + 1_000)).toBe(playing);
    const next = playBotPetEvents(playing, [win, loss], loss.atMs + BOT_PET_MOMENT_MS);
    expect(next.playing?.kind).toBe("win");
    expect(next.played).toEqual(["session:run-2:failed", "goal:run-1"]);
    expect(playBotPetEvents(next, [win, loss], loss.atMs + 2 * BOT_PET_MOMENT_MS)).toBe(next);
  });

  it("lets news that went stale while the client was away pass", () => {
    const seen = playBotPetEvents(undefined, [], win.atMs - 1_000);
    expect(playBotPetEvents(seen, [win], win.atMs + 60 * 60_000)).toBe(seen);
  });

  it("cheers green checks only right after red ones", () => {
    const link = (checksState: "failing" | "passing", headSha: string) => ({
      url: "https://github.com/o/r/pull/1",
      watch: { headSha },
      snapshot: {
        state: "open",
        checksState,
        syncedAt: "2026-12-10T10:00:00.000Z",
        updatedAt: null,
        headBranch: "feat",
      },
    });
    const eventsFor = (checks: "failing" | "passing", head: string) =>
      botPetEvents({
        bot: { recentRuns: [] },
        shell: { pullRequests: [link(checks, head)] as never },
        sessionShells: new Map(),
      });
    const nowMs = at("2026-12-10T10:01:00.000Z");
    const seen = playBotPetEvents(undefined, [], nowMs);
    expect(playBotPetEvents(seen, eventsFor("passing", "a"), nowMs)).toBe(seen);
    const red = playBotPetEvents(seen, eventsFor("failing", "a"), nowMs);
    expect(red.playing?.kind).toBe("loss");
    const green = playBotPetEvents(red, eventsFor("passing", "b"), nowMs + BOT_PET_MOMENT_MS);
    expect(green.playing?.kind).toBe("win");
    const again = playBotPetEvents(green, eventsFor("passing", "c"), nowMs + 2 * BOT_PET_MOMENT_MS);
    expect(again).toBe(green);
  });

  it("celebrates with confetti, and never over needs-you", () => {
    const bot = {
      id: BotId.make("bot-1"),
      recentRuns: [],
      paused: false,
      updatedAt: "2026-12-10T10:00:00.000Z",
    };
    const base = {
      bot,
      shell: null,
      lastVisitedAt: null,
      reaction: null,
      replying: false,
      nowMs: at("2026-12-10T10:05:00.000Z"),
    };
    expect(resolveBotPresence({ ...base, moment: "win" })).toMatchObject({
      state: "happy",
      celebrating: true,
    });
    expect(resolveBotPresence({ ...base, moment: "win", pet: { learned: ["dance"] } }).state).toBe(
      "dance",
    );
    expect(resolveBotPresence({ ...base, moment: "loss" })).toMatchObject({
      state: "oops",
      celebrating: false,
    });
    expect(resolveBotPresence({ ...base, moment: "win", sessionsNeedYou: true })).toMatchObject({
      state: "needs-you",
      celebrating: false,
    });
  });
});

describe("botPetMood", () => {
  // oxlint-disable-next-line effecttsgo/global-date -- Local times, as the viewer lives them, which Effect's DateTime only reaches through a zone.
  const local = (day: number, hour: number) => new Date(2026, 11, day, hour, 30).getTime();
  // oxlint-disable-next-line effecttsgo/global-date -- Matches the local times above.
  const iso = (ms: number) => new Date(ms).toISOString();
  const runsAt = (...times: ReadonlyArray<number>) =>
    times.map((ms, index) => ({
      runId: RunId.make(`run-${index}`),
      outcome: "replied" as const,
      at: iso(ms),
    }));
  const mood = (overrides: Partial<Parameters<typeof botPetMood>[0]> = {}) =>
    botPetMood({
      bot: { recentRuns: [] },
      events: [],
      lastActiveAtMs: local(10, 8),
      nowMs: local(10, 9),
      ...overrides,
    });

  it("is tired the morning after a night of work, and only in the morning", () => {
    const night = runsAt(local(9, 23), local(10, 1), local(10, 3));
    expect(mood({ bot: { recentRuns: night } })).toBe("tired");
    expect(mood({ bot: { recentRuns: night }, nowMs: local(10, 15) })).toBeNull();
    expect(mood({ bot: { recentRuns: runsAt(local(10, 1), local(10, 1)) } })).toBeNull();
  });

  it("is happy when thanked, playful after wins, bored after idle days", () => {
    expect(mood({ bot: { recentRuns: [], thanks: 3 } })).toBe("happy");
    const wins = [1, 2, 3].map((index) => ({
      id: `goal:${index}`,
      kind: "win" as const,
      atMs: local(10, 8),
    }));
    expect(mood({ events: wins })).toBe("playful");
    expect(mood({ lastActiveAtMs: local(7, 9) })).toBe("bored");
    expect(mood()).toBeNull();
  });

  it("greets in its mood and leans its flourishes that way", () => {
    const bot = {
      id: BotId.make("bot-1"),
      recentRuns: [],
      paused: false,
      updatedAt: iso(local(10, 8)),
      thanks: 5,
    };
    const greeted = resolveBotPresence({
      bot,
      shell: null,
      lastVisitedAt: null,
      reaction: null,
      replying: false,
      greeting: true,
      nowMs: local(10, 14),
    });
    expect(greeted).toMatchObject({ state: "happy", reacting: true });
    let happyFlourishes = 0;
    let playfulFlourishes = 0;
    for (let minute = 0; minute < 2_000; minute += 1) {
      const pick = botAmbientMotion({
        botId: "bot-1",
        status: "idle",
        nowMs: local(10, 14) + minute * 60_000,
        localHour: 14,
        workingSinceMs: null,
        waitingOnOthers: false,
        learned: ["purr", "zoomies"],
        mood: "happy",
      });
      if (pick === "purr") happyFlourishes += 1;
      if (pick === "zoomies") playfulFlourishes += 1;
    }
    expect(happyFlourishes).toBeGreaterThan(playfulFlourishes);
  });
});

describe("placeBotChatSessions", () => {
  const environmentId = EnvironmentId.make("env-bot");
  const ref = (threadId: string, env = environmentId) => ({
    environmentId: env,
    threadId: ThreadId.make(threadId),
  });
  const start = (threadId: string, startedAt: string) => ({ ref: ref(threadId), startedAt });
  const reply = (createdAt: string, text = "ok") => ({ createdAt, text });
  const ids = (refs: ReadonlyArray<{ readonly threadId: string }> | undefined) =>
    refs?.map((each) => each.threadId) ?? [];

  it("shows each session once, under the latest reply linking it", () => {
    const aws = ref("aws");
    const placed = placeBotChatSessions(
      [
        reply("2026-12-12T10:00:10.000Z", "Starting it"),
        reply("2026-12-12T10:05:00.000Z", `See ${formatThreadLink(aws, "AWS")}`),
        reply("2026-12-12T10:06:00.000Z", "Unrelated"),
        reply("2026-12-12T10:09:00.000Z", `Still on ${formatHostedThreadLink(aws, "AWS")}`),
      ],
      [start("aws", "2026-12-12T10:00:00.000Z")],
      environmentId,
    );
    expect(Array.from(placed.byReply, ids)).toEqual([[], [], [], ["aws"]]);
    expect(placed.trailing).toEqual([]);
  });

  it("keeps a session no reply links under the first reply after it started", () => {
    const placed = placeBotChatSessions(
      [
        reply("2026-12-12T10:00:10.000Z"),
        reply("2026-12-12T10:05:00.000Z", `About ${formatThreadLink(ref("other"))}`),
      ],
      [start("quiet", "2026-12-12T10:00:00.000Z")],
      environmentId,
    );
    expect(Array.from(placed.byReply, ids)).toEqual([["quiet"], []]);
  });

  it("leaves a session for the end until a reply after its start, even one linking it early", () => {
    // A v1 link names no environment; it resolves to the one session with that id.
    const linked = ref("later", EnvironmentId.make("env-linked-machine"));
    const placed = placeBotChatSessions(
      [
        reply(
          "2026-12-12T10:00:00.000Z",
          `Will start ${formatThreadLink({ environmentId: null, threadId: linked.threadId })}`,
        ),
      ],
      [{ ref: linked, startedAt: "2026-12-12T10:01:00.000Z" }],
      environmentId,
    );
    expect(Array.from(placed.byReply, ids)).toEqual([[]]);
    expect(ids(placed.trailing)).toEqual(["later"]);
  });
});

describe("botSessionPillsShown", () => {
  it("drops finished sessions and puts what needs the user first", () => {
    expect(
      botSessionPillsShown([
        { id: "done", status: "done" as const },
        { id: "working", status: "working" as const },
        { id: "stopped", status: "stopped" as const },
        { id: "starting", status: null },
        { id: "failed", status: "failed" as const },
        { id: "needs", status: "needs-input" as const },
      ]).map((state) => state.id),
    ).toEqual(["needs", "failed", "working", "starting"]);
  });
});
