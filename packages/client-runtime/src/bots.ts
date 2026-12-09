import {
  BOT_DAILY_RUN_CAP_MAX,
  BOT_PET_BASE_STATES,
  BUILT_IN_BOT_PET_IDS,
  isBuiltInBotPetId,
  type Bot,
  BOT_UI_ACTION_DATA_MAX_CHARS,
  BOT_UI_ACTION_MESSAGE_ID_PREFIX,
  BOT_MAKER_MESSAGE_ID_PREFIX,
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX,
  type BotArtifactEntry,
  type BotPetBaseState,
  type BotPetListResult,
  type BotPetOverlay,
  type BotSession,
  type BuiltInBotPetId,
  type CustomBotPet,
  type OrchestrationV2ThreadShell,
  type OrchestrationV2TurnItem,
  type RunId,
  BotUiActionInput,
} from "@t3tools/contracts";
import * as DateTime from "effect/DateTime";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";

import type { EnvironmentThreadShell } from "./state/models.ts";
import {
  resolveThreadListRowStatus,
  type ThreadListRowStatusInput,
  type ThreadListStatus,
} from "./state/threadStatus.ts";

/**
 * How much to scale each built-in pet when drawn, so their resting bodies look the same size. The
 * sheet pipeline fits every frame of a pet into its cell, so a pet whose motions span the cell
 * (the dog jumps and sprawls) rests smaller; growing it in the sheet would crop those
 * motions. Measured from each sheet's idle frame; drawing past the cell edge is expected.
 */
export const BUILT_IN_BOT_PET_DISPLAY_SCALE: Readonly<Record<BuiltInBotPetId, number>> = {
  cat: 1.15,
  dog: 1.25,
  "guinea-pig": 0.92,
  rabbit: 1.1,
  hamster: 1,
  mouse: 1.12,
  parrot: 0.98,
  goldfish: 0.9,
};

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
  /** Quiet runs, and running ones until they settle, since a run may still decide to stay quiet. */
  readonly whole: ReadonlySet<RunId>;
  /** Runs a delegated task's result started while nobody watched: only the reply shows. */
  readonly prompts: ReadonlySet<RunId>;
}

export function botHiddenRuns(bot: Pick<Bot, "recentRuns">): BotHiddenRuns {
  const whole = new Set<RunId>();
  const prompts = new Set<RunId>();
  for (const run of bot.recentRuns) {
    if (run.outcome === "stayed_quiet" || run.outcome === "running") whole.add(run.runId);
    if (run.trigger === "task") prompts.add(run.runId);
  }
  return { whole, prompts };
}

// Every prompt in a bot's thread that wakes it with nobody there carries one of these ids.
const WAKE_MESSAGE_ID_PREFIXES = [
  BOT_UI_ACTION_MESSAGE_ID_PREFIX,
  BOT_SESSION_WAKE_MESSAGE_ID_PREFIX,
  PULL_REQUEST_WATCH_WAKE_MESSAGE_ID_PREFIX,
];

/**
 * A prompt that woke the bot with nobody there (a routine, a page action, a watched session or
 * pull request, or a delegated task's result) is the bot's to read: only the reply shows. A run
 * the bot kept quiet, or has not settled yet, shows nothing at all.
 */
export function isHiddenBotTurnItem(item: BotTurnItem, hidden: BotHiddenRuns): boolean {
  if (item.type === "user_message") {
    const messageId = item.messageId ?? "";
    if (
      item.scheduledTaskId !== undefined ||
      WAKE_MESSAGE_ID_PREFIXES.some((prefix) => messageId.startsWith(prefix)) ||
      (item.runId !== null && hidden.prompts.has(item.runId))
    ) {
      return true;
    }
  }
  return item.runId !== null && hidden.whole.has(item.runId);
}

type BotTurnItem = Pick<OrchestrationV2TurnItem, "type" | "runId"> & {
  readonly scheduledTaskId?: unknown;
  readonly messageId?: string;
};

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
    return items.filter(({ item }) => !isHiddenBotTurnItem(item, hidden));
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
 * Everything a bot's avatar and status line show, from the bot and its thread's shell. A
 * `bot_react` reaction plays over the status-driven state until the server clears it.
 */
export function resolveBotPresence(input: {
  readonly bot: Pick<Bot, "recentRuns" | "paused" | "updatedAt">;
  readonly shell: BotPresenceShell | null;
  readonly lastVisitedAt: string | null | undefined;
  readonly reaction: string | null;
  readonly replying: boolean;
  readonly live?: BotLiveActivity | null;
  readonly greeting?: boolean;
  readonly nowMs: number;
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
  const status: ThreadListStatus =
    shell === null
      ? "ready"
      : resolveThreadListRowStatus({ ...shell, lastVisitedAt: input.lastVisitedAt });
  const lastActiveAt = shell?.latestRun?.completedAt ?? shell?.updatedAt ?? bot.updatedAt;
  const state = resolveBotPetState({
    status,
    paused: bot.paused,
    unreadCount,
    hovered: input.greeting === true,
    live: input.live ?? (input.replying ? "reply" : null),
    lastActiveAtMs: Date.parse(lastActiveAt),
    nowMs: input.nowMs,
  });
  return { state: input.reaction ?? state, reacting: input.reaction !== null, unreadCount };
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
      learned: custom.states.slice(BOT_PET_BASE_STATES.length),
    };
  }
  const builtIn = isBuiltInBotPetId(petId) ? petId : BUILT_IN_BOT_PET_IDS[0];
  const overlay = list?.overlays.find((entry) => entry.petId === builtIn) ?? null;
  return {
    kind: "built-in",
    builtIn,
    overlay,
    states: BOT_PET_BASE_STATES,
    learned: overlay?.states ?? [],
  };
}

/** The bot's own page, `ui/index.html` in its folder. */
export const botUiIndexPath = (bot: Pick<Bot, "folder">) =>
  `${bot.folder.replace(/[\\/]+$/u, "")}/ui/index.html`;

/** What a bot's page posts to wake the bot: `{ type: "t3-bot-action", action, data? }`. */
const BotUiActionMessage = Schema.Struct({
  type: Schema.Literal("t3-bot-action"),
  action: BotUiActionInput.fields.action,
  data: BotUiActionInput.fields.data,
});
const decodeBotUiActionMessage = Schema.decodeUnknownOption(BotUiActionMessage);

/**
 * The action a page message asks for, or null for any other message. The page is agent-written,
 * so anything off-shape or over the size cap is dropped here; the server checks again.
 */
export function readBotUiAction(
  message: unknown,
): Pick<BotUiActionInput, "action" | "data"> | null {
  const decoded = Option.getOrNull(decodeBotUiActionMessage(message));
  if (decoded === null) return null;
  if (decoded.data === undefined) return { action: decoded.action };
  if (JSON.stringify(decoded.data, null, 2).length > BOT_UI_ACTION_DATA_MAX_CHARS) return null;
  return { action: decoded.action, data: decoded.data };
}
