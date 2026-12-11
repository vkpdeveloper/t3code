import {
  BOT_DAILY_RUN_CAP_MAX,
  BUILT_IN_BOT_PET_IDS,
  BUILT_IN_BOT_PET_SHEET_STATES,
  botPetMotionMoods,
  botPetStateIdFromMotion,
  learnedBotPetStates,
  isBuiltInBotPetId,
  isOrchestrationV2WorkActive,
  type Bot,
  BOT_MAKER_MESSAGE_ID_PREFIX,
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX,
  type BotActivityEntry,
  type BotArtifactEntry,
  type BotMorningBrief,
  type BotPetBaseState,
  type BotPetCare,
  type BotPetMood,
  type BotPetSpecies,
  type BotPetListResult,
  type BotPetOverlay,
  type BotSession,
  type BuiltInBotPetId,
  type CustomBotPet,
  type EnvironmentId,
  type OrchestrationV2ThreadShell,
  type OrchestrationV2TurnItem,
  type RunId,
  type ThreadId,
  type ThreadPullRequestLink,
} from "@t3tools/contracts";
import * as DateTime from "effect/DateTime";

import type { EnvironmentThreadShell } from "./state/models.ts";
import {
  resolveThreadListRowStatus,
  type ThreadListRowStatusInput,
  type ThreadListStatus,
} from "./state/threadStatus.ts";

/** Base states that loop their frames; the rest hold a still frame unless hovered. */
export const BOT_PET_MOVING_STATES: ReadonlySet<string> = new Set<BotPetBaseState>([
  "thinking",
  "working",
  "searching",
  "talking",
]);

/** What the bot's running turn is doing now, read from its newest turn item when loaded. */
export type BotLiveActivity = "reasoning" | "tool" | "search" | "reply";

// A bot that has done nothing for this long dozes off.
const BOT_SLEEP_AFTER_MS = 30 * 60 * 1_000;

type LiveTurnItem = Pick<OrchestrationV2TurnItem, "type" | "runId" | "toolSurface"> & {
  readonly streaming?: boolean;
};

export function botLiveActivity(
  items: ReadonlyArray<{ readonly item: LiveTurnItem }>,
  activeRunId: RunId | null,
): BotLiveActivity | null {
  if (activeRunId === null) return null;
  const latest = items.findLast(({ item }) => item.runId === activeRunId)?.item;
  if (latest === undefined) return null;
  if (latest.type === "reasoning") return "reasoning";
  if (latest.type === "assistant_message") return latest.streaming === true ? "reply" : null;
  if (latest.type === "web_search" || latest.toolSurface === "browser") return "search";
  if (
    latest.type === "command_execution" ||
    latest.type === "file_change" ||
    latest.type === "file_search" ||
    latest.type === "dynamic_tool" ||
    latest.type === "subagent" ||
    latest.type === "todo_list"
  ) {
    return "tool";
  }
  return null;
}

export function resolveBotPetState(input: {
  readonly status: ThreadListStatus;
  readonly paused: boolean;
  readonly unreadCount: number;
  readonly hovered: boolean;
  readonly live: BotLiveActivity | null;
  /** When the bot last did anything; null if never. */
  readonly lastActiveAtMs: number | null;
  readonly nowMs: number;
}): BotPetBaseState {
  if (input.status === "approval" || input.status === "input" || input.status === "request")
    return "needs-you";
  if (input.status === "failed" || input.status === "limited") return "oops";
  if (input.status === "preparing" || input.status === "working" || input.status === "waiting") {
    if (input.live === "reply") return "talking";
    if (input.live === "search") return "searching";
    if (input.live === "tool") return "working";
    return input.live === "reasoning" || input.status === "preparing" ? "thinking" : "working";
  }
  if (input.hovered) return "greeting";
  if (input.unreadCount > 0) return "happy";
  if (
    input.paused ||
    (input.lastActiveAtMs !== null && input.nowMs - input.lastActiveAtMs > BOT_SLEEP_AFTER_MS)
  ) {
    return "sleeping";
  }
  return "idle";
}

/** What a bot's chat leaves out, from its recent unattended runs. */
export interface BotHiddenRuns {
  /**
   * Runs that ended quiet. A running one shows its live work like any turn, and goes once it
   * ends quiet.
   */
  readonly whole: ReadonlySet<RunId>;
  /** Runs a delegated task's result started while nobody watched: only the reply shows. */
  readonly prompts: ReadonlySet<RunId>;
}

export function botHiddenRuns(bot: Pick<Bot, "recentRuns">): BotHiddenRuns {
  const whole = new Set<RunId>();
  const prompts = new Set<RunId>();
  for (const run of bot.recentRuns) {
    // A tag's answer shows in the tagged thread, so its run would only repeat it here.
    if (run.outcome === "stayed_quiet" || run.trigger === "tag") whole.add(run.runId);
    if (run.trigger === "task") prompts.add(run.runId);
  }
  return { whole, prompts };
}

// Every prompt in a bot's thread that wakes it with nobody there carries one of these ids.
const WAKE_MESSAGE_ID_PREFIXES = [
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX,
];

type BotTurnItem = Pick<OrchestrationV2TurnItem, "type" | "runId"> & {
  readonly scheduledTaskId?: unknown;
  readonly messageId?: string;
  readonly createdBy?: string;
};

const isWakePrompt = (item: BotTurnItem) =>
  item.type === "user_message" &&
  (item.scheduledTaskId !== undefined ||
    WAKE_MESSAGE_ID_PREFIXES.some((prefix) => item.messageId?.startsWith(prefix) === true));

/** Something the user typed into the bot's chat, possibly steered into a run something else woke. */
const isUserPrompt = (item: BotTurnItem) =>
  item.type === "user_message" && item.createdBy === "user" && !isWakePrompt(item);

/**
 * A prompt that woke the bot with nobody there (a routine, a watched session or pull request,
 * or a delegated task's result) is the bot's to read: only the reply shows. A run
 * that ended quiet shows nothing at all, unless the user wrote into it (`userRunIds`).
 */
function isHiddenBotTurnItem(
  item: BotTurnItem,
  hidden: BotHiddenRuns,
  userRunIds: ReadonlySet<RunId>,
): boolean {
  if (isWakePrompt(item)) return true;
  if (isUserPrompt(item)) return false;
  if (item.type === "user_message" && item.runId !== null && hidden.prompts.has(item.runId)) {
    return true;
  }
  return item.runId !== null && hidden.whole.has(item.runId) && !userRunIds.has(item.runId);
}

const isBotMakerBrief = (item: BotTurnItem | undefined) =>
  item?.type === "user_message" && item.messageId?.startsWith(BOT_MAKER_MESSAGE_ID_PREFIX) === true;

/**
 * The turn items a thread shows. In a bot's chat (`hidden` set) see `isHiddenBotTurnItem`;
 * in any other thread only a bot maker's opening brief, so it opens on the maker's first question.
 * Returns `items` itself when nothing is hidden.
 */
export function visibleBotTurnItems<T extends { readonly item: BotTurnItem }>(
  items: ReadonlyArray<T>,
  hidden: BotHiddenRuns | null,
): ReadonlyArray<T> {
  if (hidden !== null) {
    const userRunIds = new Set(
      items.flatMap(({ item }) => (isUserPrompt(item) && item.runId !== null ? [item.runId] : [])),
    );
    return items.filter(({ item }) => !isHiddenBotTurnItem(item, hidden, userRunIds));
  }
  return isBotMakerBrief(items[0]?.item) ? items.slice(1) : items;
}

/**
 * New bot messages since the user last opened the thread: replies to unattended runs, plus the
 * latest reply to the user's own message. Running, quiet and failed unattended runs count for
 * nothing.
 */
export function botUnreadCount(input: {
  readonly recentRuns: Bot["recentRuns"];
  readonly lastVisitedAt: string | null | undefined;
  readonly latestRun: {
    readonly runId: RunId;
    readonly status: string;
    readonly completedAt: string | null;
  } | null;
}): number {
  const visitedMs =
    input.lastVisitedAt == null ? Number.NEGATIVE_INFINITY : Date.parse(input.lastVisitedAt);
  const after = (at: string | null) => at !== null && Date.parse(at) > visitedMs;
  const unattended = input.recentRuns.filter(
    (run) => run.outcome === "replied" && after(run.at),
  ).length;
  const latest = input.latestRun;
  const attendedReply =
    latest !== null &&
    latest.status === "completed" &&
    after(latest.completedAt) &&
    !input.recentRuns.some((run) => run.runId === latest.runId);
  return unattended + (attendedReply ? 1 : 0);
}

/**
 * Whether the thread's active run is writing its reply, from the shell alone: its latest visible
 * message is the assistant's and changed after the run started.
 */
export function botShellIsReplying(
  shell: Pick<
    OrchestrationV2ThreadShell,
    "activeRunId" | "activityRunStartedAt" | "latestVisibleMessage"
  >,
): boolean {
  const message = shell.latestVisibleMessage;
  const startedAt = shell.activityRunStartedAt;
  return (
    shell.activeRunId !== null &&
    message?.role === "assistant" &&
    startedAt != null &&
    DateTime.toEpochMillis(message.updatedAt) >= DateTime.toEpochMillis(startedAt)
  );
}

/** Base states that play their frames once when the pet enters them, then hold a still frame. */
export const BOT_PET_ONE_SHOT_STATES: ReadonlySet<string> = new Set<BotPetBaseState>([
  "greeting",
  "happy",
  "oops",
  "needs-you",
]);

type BotPresenceShell = ThreadListRowStatusInput &
  Pick<EnvironmentThreadShell, "latestRun" | "updatedAt">;

/**
 * When the bot last did anything, for dozing off. A change to the bot itself counts, so it is
 * awake right after Resume.
 */
export function botLastActiveAtMs(
  bot: Pick<Bot, "updatedAt">,
  shell: Pick<EnvironmentThreadShell, "latestRun" | "updatedAt"> | null,
): number {
  const threadActiveAt = shell?.latestRun?.completedAt ?? shell?.updatedAt;
  const botMs = Date.parse(bot.updatedAt);
  return threadActiveAt == null ? botMs : Math.max(botMs, Date.parse(threadActiveAt));
}

// A bot that has worked this long is tired.
const BOT_TIRED_AFTER_MS = 2 * 60 * 60 * 1_000;
const MINUTE_MS = 60_000;

/** How long a flourish plays at the start of its minute before the pet goes back to its state. */
export const BOT_AMBIENT_MOTION_MS = 2_500;

// The states a pet breaks into a flourish from, and its chance in any one minute.
const BOT_AMBIENT_CHANCE: Readonly<Partial<Record<string, number>>> = {
  thinking: 1 / 4,
  working: 1 / 4,
  searching: 1 / 4,
  idle: 1 / 10,
};

/**
 * A number in [0, 1) from the bot, the minute and what it is for, the same on every surface, so
 * the sidebar, the header and the desktop pet pick the same flourish without talking.
 */
function botAmbientRoll(botId: string, slot: number, salt: string): number {
  let hash = 0x811c9dc5;
  for (const char of `${botId}:${slot}:${salt}`) {
    hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193);
  }
  // FNV-1a spreads poorly over near-identical keys; this finalizer mixes every bit.
  hash = Math.imul(hash ^ (hash >>> 16), 0x85ebca6b);
  hash = Math.imul(hash ^ (hash >>> 13), 0xc2b2ae35);
  return ((hash ^ (hash >>> 16)) >>> 0) / 2 ** 32;
}

interface BotAmbientInput {
  readonly botId: string;
  /** The status-driven pet state. */
  readonly status: string;
  /** Epoch ms in the minute being played. */
  readonly nowMs: number;
  /** The viewer's local hour, 0 to 23. */
  readonly localHour: number;
  /** When its run or its earliest still-running watched session started; null when none runs. */
  readonly workingSinceMs: number | null;
  /** Its turn is waiting on sessions or subagents. */
  readonly waitingOnOthers: boolean;
  readonly learned: ReadonlyArray<string>;
  readonly moods?: Readonly<Record<string, ReadonlyArray<BotPetMood>>> | undefined;
  /** How the pet feels lately (`botPetMood`): its flourishes lean that way. */
  readonly mood?: BotPetMood | null;
}

const workedHours = (input: Pick<BotAmbientInput, "workingSinceMs" | "nowMs">) =>
  input.workingSinceMs !== null && input.nowMs - input.workingSinceMs >= BOT_TIRED_AFTER_MS;

// How much a pet's lasting mood weighs against the moods of the moment.
const BOT_LASTING_MOOD_WEIGHT = 4;

function botAmbientMoodWeights(
  input: BotAmbientInput,
): ReadonlyArray<readonly [BotPetMood, number]> {
  const weights = botMomentMoodWeights(input);
  const mood = input.mood;
  if (mood == null) return weights;
  return [
    ...weights.filter(([candidate]) => candidate !== mood),
    [mood, BOT_LASTING_MOOD_WEIGHT + (weights.find(([candidate]) => candidate === mood)?.[1] ?? 0)],
  ];
}

function botMomentMoodWeights(
  input: BotAmbientInput,
): ReadonlyArray<readonly [BotPetMood, number]> {
  if (input.status === "idle") {
    return input.localHour >= 22 || input.localHour < 6
      ? [
          ["tired", 3],
          ["bored", 1],
        ]
      : [
          ["playful", 2],
          ["bored", 2],
          ["happy", 1],
        ];
  }
  if (input.waitingOnOthers) {
    return [
      ["waiting", 3],
      ["bored", 2],
    ];
  }
  if (workedHours(input)) {
    return [
      ["tired", 4],
      ["bored", 1],
    ];
  }
  return [
    ["playful", 2],
    ["bored", 2],
    ["waiting", 1],
  ];
}

/**
 * A learned motion that feels like `mood`, picked by `roll`. Without one, a base state stands in:
 * tired sleeps, waiting thinks, a busy pet searches and a resting one plays its idle frames.
 */
function botPetMoodMotion(
  input: Pick<BotAmbientInput, "status" | "learned" | "moods">,
  mood: BotPetMood,
  roll: number,
): string {
  const picked = learnedMoodMotion(input, [mood], roll);
  if (picked !== undefined) return picked;
  if (mood === "tired") return "sleeping";
  if (mood === "waiting") return "thinking";
  return input.status === "idle" ? "idle" : "searching";
}

function learnedMoodMotion(
  input: Pick<BotAmbientInput, "learned" | "moods">,
  moods: ReadonlyArray<BotPetMood>,
  roll: number,
): string | undefined {
  const matching = input.learned.filter((stateId) =>
    botPetMotionMoods(stateId, input.moods).some((mood) => moods.includes(mood)),
  );
  return matching[Math.floor(roll * matching.length)];
}

/** How a pet says hello in `mood`: a learned motion that fits, else a base state close to it. */
function botPetGreetingMotion(
  input: Pick<BotAmbientInput, "learned" | "moods">,
  mood: BotPetMood,
  roll: number,
): string {
  const picked = learnedMoodMotion(input, [mood], roll);
  if (picked !== undefined) return picked;
  if (mood === "tired") return "sleeping";
  if (mood === "happy" || mood === "celebrating") return "happy";
  return "greeting";
}

/**
 * The flourish a pet plays this minute, if any, with no model involved: a pure pick from the bot
 * and the minute. Busy pets flourish one minute in four, resting ones one in ten, never two
 * minutes running; anything else (talking, happy, asleep, needs you, oops) holds its state.
 */
export function botAmbientMotion(input: BotAmbientInput): string | null {
  const chance = BOT_AMBIENT_CHANCE[input.status];
  if (chance === undefined) return null;
  const slot = Math.floor(input.nowMs / MINUTE_MS);
  if (botAmbientRoll(input.botId, slot, "play") >= chance) return null;
  if (botAmbientRoll(input.botId, slot - 1, "play") < chance) return null;
  const weights = botAmbientMoodWeights(input);
  const total = weights.reduce((sum, [, weight]) => sum + weight, 0);
  let left = botAmbientRoll(input.botId, slot, "mood") * total;
  const mood = weights.find(([, weight]) => (left -= weight) < 0)?.[0] ?? weights[0]![0];
  return botPetMoodMotion(input, mood, botAmbientRoll(input.botId, slot, "motion"));
}

const BOT_PET_EATING_WORDS = ["eat", "munch", "chew", "nibbl", "snack", "food", "feed", "treat"];

/**
 * What a pet plays when the user feeds or pets it. Feeding plays a learned eating motion, read
 * from its name; petting a learned happy, else playful, one. Without one it plays happy.
 */
export function botPetCareMotion(
  care: BotPetCare,
  pet: Pick<BotAmbientInput, "learned" | "moods">,
): string {
  const feels = (mood: BotPetMood) => (stateId: string) =>
    botPetMotionMoods(stateId, pet.moods).includes(mood);
  const picked =
    care === "feed"
      ? pet.learned.find((stateId) =>
          stateId
            .split("-")
            .some((word) => BOT_PET_EATING_WORDS.some((eating) => word.startsWith(eating))),
        )
      : (pet.learned.find(feels("happy")) ?? pet.learned.find(feels("playful")));
  return picked ?? "happy";
}

/**
 * Something that just went well (`win`) or badly (`loss`) in work a bot owns or watches, which
 * its pet reacts to for a moment. Ids are stable, so each plays once.
 */
export interface BotPetEvent {
  readonly id: string;
  readonly kind: "win" | "loss";
  readonly atMs: number;
  /** Plays only right after this pull request's checks failed: green after red. */
  readonly afterFailedChecks?: string;
}

type BotPetEventShell = Pick<
  EnvironmentThreadShell,
  "latestRun" | "hasPendingApprovals" | "hasPendingUserInput" | "pullRequests"
>;

const checksEventPrefix = (url: string) => `pr:${url}:checks-`;

function pullRequestEvents(link: ThreadPullRequestLink): ReadonlyArray<BotPetEvent> {
  const snapshot = link.snapshot;
  if (snapshot === null) return [];
  if (snapshot.state === "merged") {
    return [
      {
        id: `pr:${link.url}:merged`,
        kind: "win",
        atMs: Date.parse(snapshot.mergedAt ?? snapshot.syncedAt),
      },
    ];
  }
  const checks = snapshot.checksState;
  if (snapshot.state !== "open" || (checks !== "failing" && checks !== "passing")) return [];
  // A new push is a new head; checks that go red again on it react again.
  const head =
    link.watch?.headSha ?? link.endedWatch?.headSha ?? snapshot.updatedAt ?? snapshot.headBranch;
  const prefix = checksEventPrefix(link.url);
  const atMs = Date.parse(snapshot.syncedAt);
  return checks === "failing"
    ? [{ id: `${prefix}failing:${head}`, kind: "loss", atMs }]
    : [{ id: `${prefix}passing:${head}`, kind: "win", atMs, afterFailedChecks: link.url }];
}

/**
 * What the pet can react to, from data the client already has: goals its watched sessions met,
 * how the sessions it started or watches last ended, and the pull requests it watches or its
 * sessions opened.
 */
export function botPetEvents(input: {
  readonly bot: Pick<Bot, "recentRuns" | "sessions">;
  /** The bot's own thread. */
  readonly shell: Pick<EnvironmentThreadShell, "pullRequests"> | null;
  /** By `threadId`, the shells of the sessions it started or watches, where loaded. */
  readonly sessionShells: ReadonlyMap<string, BotPetEventShell | null>;
}): ReadonlyArray<BotPetEvent> {
  const events: Array<BotPetEvent> = [];
  for (const run of input.bot.recentRuns) {
    if (run.notice?._tag === "goal_met") {
      events.push({ id: `goal:${run.runId}`, kind: "win", atMs: Date.parse(run.at) });
    }
  }
  for (const link of input.shell?.pullRequests ?? []) {
    if (link.watch !== undefined || link.endedWatch !== undefined) {
      events.push(...pullRequestEvents(link));
    }
  }
  for (const session of input.bot.sessions ?? []) {
    if (!session.startedByBot && !session.watching) continue;
    const shell = input.sessionShells.get(session.threadId);
    if (shell == null) continue;
    for (const link of shell.pullRequests) events.push(...pullRequestEvents(link));
    const run = shell.latestRun;
    if (run === null || run.completedAt === null) continue;
    const atMs = Date.parse(run.completedAt);
    if (run.status === "failed") {
      events.push({ id: `session:${run.runId}:failed`, kind: "loss", atMs });
    } else if (
      run.status === "completed" &&
      session.goal === null &&
      !shell.hasPendingApprovals &&
      !shell.hasPendingUserInput
    ) {
      // A session with a goal celebrates when the goal is met, not at every stop.
      events.push({ id: `session:${run.runId}:done`, kind: "win", atMs });
    }
  }
  return events.filter((event) => !Number.isNaN(event.atMs));
}

/** How long a pet celebrates or sulks. */
export const BOT_PET_MOMENT_MS = 4_000;
// Older news than this is not news: a client that was away does not replay its day.
const BOT_PET_EVENT_FRESH_MS = 15 * MINUTE_MS;
const BOT_PET_PLAYED_KEPT = 50;

/** What a client remembers of one bot's reactions, so a reload or reconnect replays none. */
export interface BotPetMomentMemory {
  /** Event ids already played or passed over, oldest first. */
  readonly played: ReadonlyArray<string>;
  readonly playing: { readonly kind: BotPetEvent["kind"]; readonly startedAtMs: number } | null;
}

function botPetEventPlayable(event: BotPetEvent, played: ReadonlyArray<string>): boolean {
  if (played.includes(event.id)) return false;
  if (event.afterFailedChecks === undefined) return true;
  const prefix = checksEventPrefix(event.afterFailedChecks);
  return played.findLast((id) => id.startsWith(prefix))?.startsWith(`${prefix}failing:`) === true;
}

/**
 * The bot's memory after offering it `events` at `nowMs`: the newest fresh event not yet played
 * starts, unless one is still playing. The first time a client sees a bot, everything it already
 * shows counts as played. Returns `memory` itself when nothing changes.
 */
export function playBotPetEvents(
  memory: BotPetMomentMemory | undefined,
  events: ReadonlyArray<BotPetEvent>,
  nowMs: number,
): BotPetMomentMemory {
  if (memory === undefined) {
    return { played: events.map((event) => event.id).slice(-BOT_PET_PLAYED_KEPT), playing: null };
  }
  if (memory.playing !== null && nowMs < memory.playing.startedAtMs + BOT_PET_MOMENT_MS) {
    return memory;
  }
  let next: BotPetEvent | undefined;
  for (const event of events) {
    if (nowMs - event.atMs >= BOT_PET_EVENT_FRESH_MS) continue;
    if (!botPetEventPlayable(event, memory.played)) continue;
    if (next === undefined || event.atMs > next.atMs) next = event;
  }
  if (next === undefined) return memory;
  return {
    played: [...memory.played, next.id].slice(-BOT_PET_PLAYED_KEPT),
    playing: { kind: next.kind, startedAtMs: nowMs },
  };
}

const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
// Hours with work between 22:00 and 6:00 that leave a pet tired the next morning.
const BOT_TIRED_NIGHT_HOURS = 3;
const BOT_HAPPY_THANKS = 3;
const BOT_PLAYFUL_WINS = 3;
const BOT_BORED_AFTER_MS = 2 * DAY_MS;

/**
 * How a pet feels lately, from what the client already has: up most of the night is tired in the
 * morning, often thanked is happy, winning a lot is playful, and days with nothing to do is bored.
 * Null is its plain self.
 */
export function botPetMood(input: {
  readonly bot: Pick<Bot, "recentRuns" | "thanks">;
  readonly events: ReadonlyArray<BotPetEvent>;
  readonly lastActiveAtMs: number;
  readonly nowMs: number;
}): BotPetMood | null {
  // The viewer's own night, which Effect's DateTime only reaches through a zone service.
  // @effect-diagnostics-next-line globalDate:off
  const morning = new Date(input.nowMs);
  const hour = morning.getHours();
  if (hour >= 6 && hour < 12) {
    morning.setHours(6, 0, 0, 0);
    const nightEndMs = morning.getTime();
    const nightStartMs = nightEndMs - 8 * HOUR_MS;
    const nightHours = new Set(
      input.bot.recentRuns
        .map((run) => Date.parse(run.at))
        .filter((atMs) => atMs >= nightStartMs && atMs < nightEndMs)
        .map((atMs) => Math.floor(atMs / HOUR_MS)),
    );
    if (nightHours.size >= BOT_TIRED_NIGHT_HOURS) return "tired";
  }
  if ((input.bot.thanks ?? 0) >= BOT_HAPPY_THANKS) return "happy";
  const wins = input.events.filter(
    (event) => event.kind === "win" && input.nowMs - event.atMs < DAY_MS,
  ).length;
  if (wins >= BOT_PLAYFUL_WINS) return "playful";
  if (input.nowMs - input.lastActiveAtMs >= BOT_BORED_AFTER_MS) return "bored";
  return null;
}

// States nothing plays over: the user is needed or something broke.
const BOT_PET_UNINTERRUPTED_STATES: ReadonlySet<string> = new Set<BotPetBaseState>([
  "needs-you",
  "oops",
]);

/**
 * When a bot started working: its own active run, or the earliest still-running session it
 * watches. Null when none of `shells` runs.
 */
export function botWorkingSinceMs(
  shells: ReadonlyArray<Pick<EnvironmentThreadShell, "runtime"> | null>,
): number | null {
  let earliest: number | null = null;
  for (const shell of shells) {
    const startedAt = shell?.runtime?.activityStartedAt;
    if (shell?.runtime?.activeRunId == null || startedAt == null) continue;
    const ms = Date.parse(startedAt);
    if (!Number.isNaN(ms) && (earliest === null || ms < earliest)) earliest = ms;
  }
  return earliest;
}

/**
 * What a bot's avatar and status line show. Top wins: needs-you and oops; a `bot_react` reaction,
 * which the bot plays mid-turn, so it beats talking; talking; a win (`celebrating`: confetti) or a
 * loss; a tired or moody hello when the user checks in; then this minute's `flourish`, played for
 * `BOT_AMBIENT_MOTION_MS`.
 */
export function resolveBotPresence(input: {
  readonly bot: Pick<Bot, "id" | "recentRuns" | "paused" | "updatedAt" | "thanks" | "pendingOks">;
  readonly shell: BotPresenceShell | null;
  readonly lastVisitedAt: string | null | undefined;
  readonly reaction: string | null;
  readonly replying: boolean;
  readonly live?: BotLiveActivity | null;
  /** The user is checking in: hovering the pet, or opening a bot just made. */
  readonly greeting?: boolean;
  readonly nowMs: number;
  /** A session it started waits on the user. */
  readonly sessionsNeedYou?: boolean;
  readonly workingSinceMs?: number | null;
  readonly pet?: Pick<BotAmbientInput, "learned" | "moods">;
  /** Whether a flourish may play: the app is in view and nobody hovers the pet. */
  readonly ambient?: boolean;
  /** What it can react to (`botPetEvents`), which also sways its mood. */
  readonly events?: ReadonlyArray<BotPetEvent>;
  /** The reaction playing now, from `playBotPetEvents`. */
  readonly moment?: BotPetEvent["kind"] | null;
}) {
  const { bot, shell } = input;
  // Without its shell there is no visit to count from; show nothing rather than every reply.
  const unreadCount =
    shell === null
      ? 0
      : botUnreadCount({
          recentRuns: bot.recentRuns,
          lastVisitedAt: input.lastVisitedAt,
          latestRun: shell.latestRun,
        });
  // A "needs your OK" card waits on the user like a session's approval does.
  const threadStatus: ThreadListStatus =
    input.sessionsNeedYou || (bot.pendingOks ?? 0) > 0
      ? "approval"
      : shell === null
        ? "ready"
        : resolveThreadListRowStatus({ ...shell, lastVisitedAt: input.lastVisitedAt });
  const lastActiveAtMs = botLastActiveAtMs(bot, shell);
  const status = resolveBotPetState({
    status: threadStatus,
    paused: bot.paused,
    unreadCount,
    hovered: input.greeting === true,
    live: input.live ?? (input.replying ? "reply" : null),
    lastActiveAtMs,
    nowMs: input.nowMs,
  });
  const presence = (
    state: string,
    reacting: boolean,
    flourish: string | null = null,
    celebrating = false,
  ) => ({
    state,
    status,
    reacting,
    flourish,
    unreadCount,
    celebrating,
  });
  if (BOT_PET_UNINTERRUPTED_STATES.has(status)) return presence(status, false);
  if (input.reaction !== null) return presence(input.reaction, true);
  if (status === "talking") return presence(status, false);
  const pet = { learned: input.pet?.learned ?? [], moods: input.pet?.moods };
  const slot = Math.floor(input.nowMs / MINUTE_MS);
  if (input.moment === "loss") return presence("oops", true);
  if (input.moment === "win") {
    const roll = botAmbientRoll(bot.id, slot, "win");
    return presence(
      learnedMoodMotion(pet, ["celebrating", "happy"], roll) ?? "happy",
      true,
      null,
      true,
    );
  }
  const mood = botPetMood({ bot, events: input.events ?? [], lastActiveAtMs, nowMs: input.nowMs });
  const ambient = {
    botId: bot.id,
    status,
    nowMs: input.nowMs,
    // The viewer's own night, which Effect's DateTime only reaches through a zone service.
    // @effect-diagnostics-next-line globalDate:off
    localHour: new Date(input.nowMs).getHours(),
    workingSinceMs: input.workingSinceMs ?? null,
    waitingOnOthers: threadStatus === "waiting",
    ...pet,
    mood,
  };
  if (input.greeting === true && workedHours(ambient)) {
    return presence(
      botPetMoodMotion(ambient, "tired", botAmbientRoll(bot.id, slot, "tired")),
      true,
    );
  }
  if (input.greeting === true && status === "greeting" && mood !== null) {
    return presence(
      botPetGreetingMotion(ambient, mood, botAmbientRoll(bot.id, slot, "greeting")),
      true,
    );
  }
  return presence(status, false, input.ambient === true ? botAmbientMotion(ambient) : null);
}

/** What a bot's one status line says, for the client to put in its own words. */
export type BotStatusLine =
  | { readonly kind: "paused" | "needs-you" | "oops" | "sleeping" | "idle" }
  | { readonly kind: "thinking" | "working" | "searching" | "talking" }
  | { readonly kind: "new-messages"; readonly count: number }
  | { readonly kind: "session"; readonly session: BotSession };

// A session the bot started this recently is news worth a status line.
const BOT_SESSION_NEWS_MS = 60 * 60 * 1_000;

export function resolveBotStatusLine(input: {
  readonly bot: Pick<Bot, "paused" | "sessions">;
  readonly state: string;
  readonly unreadCount: number;
  readonly nowMs: number;
}): BotStatusLine {
  switch (input.state) {
    case "needs-you":
    case "oops":
    case "thinking":
    case "working":
    case "searching":
    case "talking":
      return { kind: input.state };
  }
  if (input.bot.paused) return { kind: "paused" };
  if (input.unreadCount > 0) return { kind: "new-messages", count: input.unreadCount };
  const session = input.bot.sessions?.[0];
  if (session !== undefined && input.nowMs - Date.parse(session.startedAt) < BOT_SESSION_NEWS_MS) {
    return { kind: "session", session };
  }
  return { kind: input.state === "sleeping" ? "sleeping" : "idle" };
}

/** How a session the bot started is going, from its shell; null before it has run. */
export function botSessionStatus(
  shell: Pick<
    EnvironmentThreadShell,
    "hasPendingApprovals" | "hasPendingUserInput" | "runtime" | "latestRun"
  >,
): "needs-input" | "working" | "done" | "stopped" | null {
  if (shell.hasPendingApprovals || shell.hasPendingUserInput) return "needs-input";
  if (shell.runtime?.activeRunId != null) return "working";
  if (shell.latestRun === null) return null;
  return shell.latestRun.status === "completed" ? "done" : "stopped";
}

const BOT_ARTIFACT_IMAGE = /\.(png|jpe?g|gif|webp|avif|heic)$/iu;

const isBotArtifactImage = (path: string) => BOT_ARTIFACT_IMAGE.test(path);

export interface BotArtifactFolder {
  /** Relative to the artifacts folder; empty for its top level. */
  readonly folder: string;
  readonly images: ReadonlyArray<BotArtifactEntry>;
  readonly files: ReadonlyArray<BotArtifactEntry>;
}

/** Files by the folder they sit in, top level first, images apart from other files. */
export function groupBotArtifacts(
  entries: ReadonlyArray<BotArtifactEntry>,
): ReadonlyArray<BotArtifactFolder> {
  const folders = new Map<string, { images: BotArtifactEntry[]; files: BotArtifactEntry[] }>();
  for (const entry of entries) {
    if (entry.kind !== "file") continue;
    const slash = entry.path.lastIndexOf("/");
    const folder = slash < 0 ? "" : entry.path.slice(0, slash);
    const group = folders.get(folder) ?? { images: [], files: [] };
    (isBotArtifactImage(entry.path) ? group.images : group.files).push(entry);
    folders.set(folder, group);
  }
  return [...folders]
    .sort(([left], [right]) => (left === "" ? -1 : right === "" ? 1 : left.localeCompare(right)))
    .map(([folder, group]) => ({ folder, ...group }));
}

/**
 * Bots that need their machine named beside them: those whose name another environment's bot
 * also uses. Keys come from `key`.
 */
export function botsNeedingMachineLabel<T extends { readonly environmentId: string }>(
  bots: ReadonlyArray<T & { readonly bot: Pick<Bot, "name"> }>,
  key: (entry: T & { readonly bot: Pick<Bot, "name"> }) => string,
): ReadonlySet<string> {
  const environmentsByName = new Map<string, Set<string>>();
  for (const entry of bots) {
    const name = entry.bot.name.trim().toLocaleLowerCase();
    const environments = environmentsByName.get(name) ?? new Set();
    environments.add(entry.environmentId);
    environmentsByName.set(name, environments);
  }
  return new Set(
    bots
      .filter(
        (entry) =>
          (environmentsByName.get(entry.bot.name.trim().toLocaleLowerCase())?.size ?? 0) > 1,
      )
      .map(key),
  );
}

/** A daily cap typed by the user: blank is no cap, anything else must be a whole number in range. */
export function parseBotDailyRunCap(
  text: string,
): { readonly valid: true; readonly value: number | null } | { readonly valid: false } {
  const trimmed = text.trim();
  if (trimmed === "") return { valid: true, value: null };
  if (!/^\d+$/u.test(trimmed)) return { valid: false };
  const value = Number.parseInt(trimmed, 10);
  return value >= 1 && value <= BOT_DAILY_RUN_CAP_MAX ? { valid: true, value } : { valid: false };
}

export const DEFAULT_MORNING_BRIEF_TIME = "08:00";

/** A morning brief at `time` (H:MM, 24-hour) in this device's time zone; null when it is not a time. */
export function localMorningBrief(time: string): BotMorningBrief | null {
  const match = /^(\d{1,2}):(\d{2})$/u.exec(time.trim());
  if (match === null) return null;
  const hour = Number(match[1]);
  const minute = Number(match[2]);
  if (hour > 23 || minute > 59) return null;
  return {
    time: `${String(hour).padStart(2, "0")}:${match[2]}`,
    timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC",
  };
}

/**
 * Which sheets draw a pet. A custom pet keeps every state on its own sheet; a built-in pet draws
 * its base states from the bundled sheet and learned ones from its overlay. A pet this client
 * cannot find, such as one from a newer server, draws as the first built-in.
 */
export function resolveBotPetSheets(
  list: Pick<BotPetListResult, "custom" | "overlays"> | null,
  petId: string,
):
  | {
      readonly kind: "custom";
      readonly pet: CustomBotPet;
      readonly states: ReadonlyArray<string>;
      readonly learned: ReadonlyArray<string>;
    }
  | {
      readonly kind: "built-in";
      readonly builtIn: BuiltInBotPetId;
      readonly overlay: BotPetOverlay | null;
      readonly states: ReadonlyArray<string>;
      readonly learned: ReadonlyArray<string>;
    } {
  const custom = list?.custom.find((pet) => pet.id === petId);
  if (custom !== undefined) {
    return {
      kind: "custom",
      pet: custom,
      states: custom.states,
      learned: learnedBotPetStates(custom.states),
    };
  }
  const builtIn = isBuiltInBotPetId(petId) ? petId : BUILT_IN_BOT_PET_IDS[0];
  const overlay = list?.overlays.find((entry) => entry.petId === builtIn) ?? null;
  return {
    kind: "built-in",
    builtIn,
    overlay,
    states: BUILT_IN_BOT_PET_SHEET_STATES,
    learned: overlay?.states ?? [],
  };
}

// Sent to the drawing model as written, so they stay English like the motions users type.
const BOT_PET_STARTER_MOTIONS: Readonly<Record<BotPetSpecies, ReadonlyArray<string>>> = {
  cat: ["stretching", "grooming", "eating", "zoomies"],
  dog: ["tail wag", "yawning", "fetching", "rolling over"],
  rabbit: ["binky", "nose twitch", "flopping"],
  "guinea-pig": ["popcorning", "munching hay"],
  hamster: ["stuffing cheeks", "yawning"],
  mouse: ["nibbling", "whisker clean"],
  parrot: ["head bob", "preening", "wing stretch"],
  goldfish: ["bubble blowing", "loop the loop"],
  other: [],
};

/** Motions to suggest teaching a pet, for its species, leaving out ones it already learned. */
export function botPetStarterMotions(
  list: Pick<BotPetListResult, "custom" | "overlays"> | null,
  petId: string,
): ReadonlyArray<string> {
  const sheets = resolveBotPetSheets(list, petId);
  const species = sheets.kind === "custom" ? sheets.pet.species : sheets.builtIn;
  return BOT_PET_STARTER_MOTIONS[species].filter(
    (motion) => !sheets.learned.includes(botPetStateIdFromMotion(motion, [])),
  );
}

/**
 * The one line a bot's chat shows while the bot works, in place of its work log: what it is doing
 * in a word. `waiting` names the subagent or session it waits on when it can: by its title, or by
 * the thread the client looks up.
 */
export type BotChatActivity =
  | { readonly kind: "exploring" | "building" | "running" | "browsing" | "thinking" }
  | {
      readonly kind: "waiting";
      readonly name: string | null;
      readonly threadId: string | null;
    };

// One object per kind, so a caller's memoized props hold while the bot keeps doing the same thing.
const BOT_CHAT_ACTIVITY = {
  exploring: { kind: "exploring" },
  building: { kind: "building" },
  running: { kind: "running" },
  browsing: { kind: "browsing" },
  thinking: { kind: "thinking" },
} as const satisfies Record<string, BotChatActivity>;

type BotChatActivityItem = Pick<
  OrchestrationV2TurnItem,
  "type" | "runId" | "status" | "title" | "toolSurface"
> & {
  readonly streaming?: boolean;
  readonly text?: string;
  readonly input?: unknown;
  readonly toolName?: string | null;
  readonly childThreadId?: string | null;
};

// Programs that only look around; a command made of nothing else is exploring, not running.
const BOT_CHAT_LOOKING_COMMANDS = new Set([
  "cat",
  "cd",
  "echo",
  "fd",
  "file",
  "find",
  "grep",
  "head",
  "jq",
  "less",
  "ls",
  "pwd",
  "rg",
  "sed",
  "stat",
  "tail",
  "tree",
  "wc",
]);
const BOT_CHAT_LOOKING_GIT = new Set(["blame", "diff", "log", "ls-files", "show", "status"]);

function commandOnlyLooks(command: string): boolean {
  // `bash -lc '...'` and the like wrap the command that matters.
  const wrapped = /^\s*(?:\S*\/)?(?:ba|z)?sh\s+-l?c\s+(['"])([\s\S]*)\1\s*$/u.exec(command);
  const body = wrapped?.[2] ?? command;
  const segments = body.split(/&&|\|\||[;|\n]/u);
  return segments.every((segment) => {
    const words = segment.trim().split(/\s+/u);
    const program = words[0]?.split("/").at(-1) ?? "";
    if (program === "") return true;
    if (program === "git") return BOT_CHAT_LOOKING_GIT.has(words[1] ?? "");
    return BOT_CHAT_LOOKING_COMMANDS.has(program);
  });
}

// A tool's own name, without an MCP server prefix such as `mcp__t3-code__`.
const toolBaseName = (toolName: string) =>
  (toolName.split("__").at(-1) ?? toolName).toLowerCase().replace(/[\s-]/gu, "_");

function dynamicToolActivity(toolName: string | null | undefined, input: unknown): BotChatActivity {
  const name = toolBaseName(toolName ?? "");
  if (/browser|preview_|playwright|web_?fetch|web_?search|computer/u.test(name)) {
    return BOT_CHAT_ACTIVITY.browsing;
  }
  if (/(^|_)wait($|_)/u.test(name)) {
    const threadId =
      typeof input === "object" && input !== null && "threadId" in input ? input.threadId : null;
    return {
      kind: "waiting",
      name: null,
      threadId: typeof threadId === "string" ? threadId : null,
    };
  }
  if (/^(read|read_?file|grep|glob|ls|list|search|find)|_(read|search|list)($|_)/u.test(name)) {
    return BOT_CHAT_ACTIVITY.exploring;
  }
  if (/^(edit|multi_?edit|write|notebook_?edit|apply_?patch)$|_(write|edit)($|_)/u.test(name)) {
    return BOT_CHAT_ACTIVITY.building;
  }
  if (/^(bash|shell|terminal|exec|execute|run)/u.test(name)) return BOT_CHAT_ACTIVITY.running;
  return BOT_CHAT_ACTIVITY.thinking;
}

export function sameBotChatActivity(
  left: BotChatActivity | null,
  right: BotChatActivity | null,
): boolean {
  if (left === null || right === null) return left === right;
  if (left.kind === "waiting" || right.kind === "waiting") {
    return (
      left.kind === "waiting" &&
      right.kind === "waiting" &&
      left.name === right.name &&
      left.threadId === right.threadId
    );
  }
  return left.kind === right.kind;
}

/**
 * What a bot's chat says it is doing, from the newest item of its running run. Null when no run
 * is active, or while the run's reply streams into its own bubble. Never reads thinking text or
 * tool output: only what kind of step runs now.
 */
export function botChatActivity(
  items: ReadonlyArray<{ readonly item: BotChatActivityItem }>,
  activeRunId: RunId | null,
): BotChatActivity | null {
  if (activeRunId === null) return null;
  let latest: BotChatActivityItem | undefined;
  let liveSubagent: BotChatActivityItem | undefined;
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const { item } = items[index]!;
    if (item.runId !== activeRunId) {
      // A run's items sit together; once they are behind, nothing older is this run's.
      if (latest !== undefined) break;
      continue;
    }
    // Notices and the user's own words say nothing about what the bot does.
    if (item.type === "user_message" || item.type === "notification") continue;
    latest ??= item;
    if (
      liveSubagent === undefined &&
      item.type === "subagent" &&
      isOrchestrationV2WorkActive(item.status)
    ) {
      liveSubagent = item;
    }
    if (latest !== undefined && liveSubagent !== undefined) break;
  }
  if (latest === undefined) return BOT_CHAT_ACTIVITY.thinking;
  if (latest.type === "assistant_message" && latest.streaming === true) {
    return (latest.text ?? "").trim() === "" ? BOT_CHAT_ACTIVITY.thinking : null;
  }
  const working = isOrchestrationV2WorkActive(latest.status);
  // Once its own step is done, a run that still has a subagent out is waiting on it.
  if (liveSubagent !== undefined && (!working || latest === liveSubagent)) {
    return {
      kind: "waiting",
      name: liveSubagent.title?.trim() || null,
      threadId: liveSubagent.childThreadId ?? null,
    };
  }
  if (latest.type === "web_search" || latest.toolSurface === "browser")
    return BOT_CHAT_ACTIVITY.browsing;
  switch (latest.type) {
    case "file_search":
      return BOT_CHAT_ACTIVITY.exploring;
    case "file_change":
      return BOT_CHAT_ACTIVITY.building;
    case "command_execution":
      return typeof latest.input === "string" && commandOnlyLooks(latest.input)
        ? BOT_CHAT_ACTIVITY.exploring
        : BOT_CHAT_ACTIVITY.running;
    case "dynamic_tool":
      return dynamicToolActivity(latest.toolName, latest.input);
    default:
      return BOT_CHAT_ACTIVITY.thinking;
  }
}

/** Messages this far apart in a bot's chat get a time between them, as in a messaging app. */
export const BOT_CHAT_TIME_GAP_MS = 60 * 60 * 1_000;

/** Whether a time goes above a message sent at `atMs`, after one sent at `previousMs`. */
export function botChatTimeBreak(previousMs: number | null, atMs: number): boolean {
  if (previousMs === null) return true;
  if (atMs - previousMs >= BOT_CHAT_TIME_GAP_MS) return true;
  // The viewer's own days, which Effect's DateTime only reaches through a zone service.
  // @effect-diagnostics-next-line globalDate:off
  return new Date(previousMs).toDateString() !== new Date(atMs).toDateString();
}

/** Away from a bot's chat this long, the user is caught up on what the bot did meanwhile. */
export const BOT_AWAY_MS = 2 * 60 * 60 * 1_000;
const BOT_AWAY_ITEMS = 3;

/**
 * When the user was last in the bot's chat (its visit watermark or their last message), if that
 * was at least `BOT_AWAY_MS` ago; null otherwise, or when they never were.
 */
export function botAwaySince(input: {
  readonly lastVisitedAt: string | null | undefined;
  readonly lastUserMessageAt: string | null | undefined;
  readonly nowMs: number;
}): number | null {
  const seen = [input.lastVisitedAt, input.lastUserMessageAt]
    .map((at) => (at == null ? Number.NaN : Date.parse(at)))
    .filter(Number.isFinite);
  if (seen.length === 0) return null;
  const since = Math.max(...seen);
  return input.nowMs - since >= BOT_AWAY_MS ? since : null;
}

/** A session in the away card. `threadId` is null for an action whose session is unknown. */
export interface BotAwayThread {
  readonly threadId: ThreadId | null;
  /** Set for a session on a linked machine. */
  readonly environmentId?: EnvironmentId | undefined;
  readonly title: string;
}

/** How many, the newest few sessions to name, and how many sessions go unnamed. */
export interface BotAwayGroup {
  readonly count: number;
  readonly items: ReadonlyArray<BotAwayThread>;
  readonly more: number;
}

export interface BotAwaySummary {
  readonly waiting: BotAwayGroup;
  readonly failed: BotAwayGroup;
  readonly stuck: BotAwayGroup;
  readonly finished: BotAwayGroup;
  /** Approvals and questions it answered. */
  readonly answered: BotAwayGroup;
  readonly secrets: BotAwayGroup;
  readonly followUps: BotAwayGroup;
}

type BotAwayShell = Pick<
  EnvironmentThreadShell,
  "title" | "hasPendingApprovals" | "hasPendingUserInput" | "latestRun"
>;

/**
 * What a bot did since `sinceMs`, from its sessions' shells (null when this client cannot see
 * one), its activity log, newest first, and its recent runs. Each session lands in one group:
 * waiting on the user, failed, stuck (stopped, or out of goal follow-ups), or finished. Null when
 * nothing happened.
 */
export function botAwaySummary(input: {
  readonly sinceMs: number;
  readonly sessions: ReadonlyArray<{
    readonly session: BotSession;
    readonly shell: BotAwayShell | null;
  }>;
  readonly activity: ReadonlyArray<
    Pick<BotActivityEntry, "outcome" | "action" | "threadId" | "startedAt" | "reason">
  >;
  readonly recentRuns: Bot["recentRuns"];
}): BotAwaySummary | null {
  const after = (at: string | null | undefined) => at != null && Date.parse(at) > input.sinceMs;
  const outOfFollowUps = new Set(
    input.recentRuns.flatMap((run) =>
      run.notice?._tag === "follow_up_limit" && after(run.at) ? [run.notice.threadId] : [],
    ),
  );
  const known = new Map(
    input.sessions.map(({ session, shell }) => [
      session.threadId,
      {
        threadId: session.threadId,
        environmentId: session.environmentId,
        title: shell?.title ?? session.title,
      } satisfies BotAwayThread,
    ]),
  );
  const waiting: Array<BotAwayThread> = [];
  const failed: Array<[number, BotAwayThread]> = [];
  const stuck: Array<[number, BotAwayThread]> = [];
  const finished: Array<[number, BotAwayThread]> = [];
  for (const { session, shell } of input.sessions) {
    const thread = known.get(session.threadId)!;
    if (shell === null) continue;
    if (shell.hasPendingApprovals || shell.hasPendingUserInput) {
      waiting.push(thread);
      continue;
    }
    const run = shell.latestRun;
    const endedMs = run?.completedAt == null ? Number.NaN : Date.parse(run.completedAt);
    if (outOfFollowUps.has(session.threadId)) {
      stuck.push([Number.isNaN(endedMs) ? input.sinceMs : endedMs, thread]);
      continue;
    }
    if (run === null || !(endedMs > input.sinceMs)) continue;
    if (run.status === "completed") finished.push([endedMs, thread]);
    else if (run.status === "failed") failed.push([endedMs, thread]);
    else if (run.status === "interrupted" || run.status === "cancelled") {
      stuck.push([endedMs, thread]);
    }
  }
  const newestFirst = (entries: Array<[number, BotAwayThread]>) =>
    group([...entries].sort(([left], [right]) => right - left).map(([, thread]) => thread));

  const actions = (action: NonNullable<BotActivityEntry["action"]>) => {
    const done = input.activity.filter(
      (entry) => entry.outcome === "acted" && entry.action === action && after(entry.startedAt),
    );
    const threads = done.map(
      (entry): BotAwayThread =>
        (entry.threadId === undefined ? undefined : known.get(entry.threadId)) ?? {
          threadId: entry.threadId ?? null,
          title: entry.reason ?? "",
        },
    );
    return { ...group(uniqueThreads(threads)), count: done.length };
  };

  const summary: BotAwaySummary = {
    waiting: group(waiting),
    failed: newestFirst(failed),
    stuck: newestFirst(stuck),
    finished: newestFirst(finished),
    answered: actions("answered"),
    secrets: actions("gave_secret"),
    followUps: actions("follow_up"),
  };
  return Object.values(summary).some((entry) => entry.count > 0) ? summary : null;
}

const group = (threads: ReadonlyArray<BotAwayThread>): BotAwayGroup => ({
  count: threads.length,
  items: threads.slice(0, BOT_AWAY_ITEMS),
  more: Math.max(0, threads.length - BOT_AWAY_ITEMS),
});

/** A key unique among a group's items: its session, or its text for an unknown session. */
export const botAwayItemKey = (thread: BotAwayThread) => thread.threadId ?? `text:${thread.title}`;

function uniqueThreads(threads: ReadonlyArray<BotAwayThread>): ReadonlyArray<BotAwayThread> {
  const seen = new Set<string>();
  return threads.filter((thread) => {
    const key = botAwayItemKey(thread);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}
