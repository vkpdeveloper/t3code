import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { BotSessionActivity } from "@t3tools/contracts/bot";
import {
  isOrchestrationV2WorkActive,
  type OrchestrationV2TurnItem,
} from "@t3tools/contracts/orchestrationV2";

/**
 * What a working bot does now. `waiting` names the subagent or session it waits on when it can: by
 * its title, or by the thread the client looks up.
 */
export type BotStep =
  | {
      readonly kind:
        | "thinking"
        | "reading"
        | "searching"
        | "editing"
        | "running"
        | "browsing"
        | "writing";
    }
  | {
      readonly kind: "waiting";
      readonly name: string | null;
      readonly threadId: string | null;
    };

// One object per kind, so a caller's memoized props hold while the bot keeps doing the same thing.
const BOT_STEP = {
  thinking: { kind: "thinking" },
  reading: { kind: "reading" },
  searching: { kind: "searching" },
  editing: { kind: "editing" },
  running: { kind: "running" },
  browsing: { kind: "browsing" },
  writing: { kind: "writing" },
} as const satisfies Record<string, BotStep>;

/** A step in the kinds a server sends for a session (`BotSessionActivity`). */
export type BotChatActivity =
  | { readonly kind: "exploring" | "building" | "running" | "browsing" | "thinking" }
  | Extract<BotStep, { readonly kind: "waiting" }>;

const BOT_CHAT_ACTIVITY = {
  thinking: { kind: "thinking" },
  reading: { kind: "exploring" },
  searching: { kind: "browsing" },
  editing: { kind: "building" },
  running: { kind: "running" },
  browsing: { kind: "browsing" },
} as const satisfies Record<string, BotChatActivity>;

const SESSION_STEP = {
  thinking: BOT_STEP.thinking,
  exploring: BOT_STEP.reading,
  building: BOT_STEP.editing,
  running: BOT_STEP.running,
  browsing: BOT_STEP.browsing,
  waiting: { kind: "waiting", name: null, threadId: null },
} as const satisfies Record<BotSessionActivity, BotStep>;

/** A session's `activity` as a step. */
export const botSessionStep = (activity: BotSessionActivity): BotStep => SESSION_STEP[activity];

type BotStepItem = Pick<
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
const LOOKING_COMMANDS = new Set([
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
const LOOKING_GIT = new Set(["blame", "diff", "log", "ls-files", "show", "status"]);

function commandOnlyLooks(command: string): boolean {
  // `bash -lc '...'` and the like wrap the command that matters.
  const wrapped = /^\s*(?:\S*\/)?(?:ba|z)?sh\s+-l?c\s+(['"])([\s\S]*)\1\s*$/u.exec(command);
  const body = wrapped?.[2] ?? command;
  const segments = body.split(/&&|\|\||[;|\n]/u);
  return segments.every((segment) => {
    const words = segment.trim().split(/\s+/u);
    const program = words[0]?.split("/").at(-1) ?? "";
    if (program === "") return true;
    if (program === "git") return LOOKING_GIT.has(words[1] ?? "");
    return LOOKING_COMMANDS.has(program);
  });
}

// A tool's own name, without an MCP server prefix such as `mcp__t3-code__`.
const toolBaseName = (toolName: string) =>
  (toolName.split("__").at(-1) ?? toolName).toLowerCase().replace(/[\s-]/gu, "_");

function dynamicToolStep(toolName: string | null | undefined, input: unknown): BotStep {
  const name = toolBaseName(toolName ?? "");
  if (/web_?fetch|web_?search/u.test(name)) return BOT_STEP.searching;
  if (/browser|preview_|playwright|computer/u.test(name)) return BOT_STEP.browsing;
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
    return BOT_STEP.reading;
  }
  if (/^(edit|multi_?edit|write|notebook_?edit|apply_?patch)$|_(write|edit)($|_)/u.test(name)) {
    return BOT_STEP.editing;
  }
  if (/^(bash|shell|terminal|exec|execute|run)/u.test(name)) return BOT_STEP.running;
  return BOT_STEP.thinking;
}

export function sameBotStep(
  left: BotStep | BotChatActivity | null,
  right: BotStep | BotChatActivity | null,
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

export const sameBotChatActivity: (
  left: BotChatActivity | null,
  right: BotChatActivity | null,
) => boolean = sameBotStep;

/**
 * What a bot does now, from the newest item of its running run. Null when no run is active.
 * Never reads thinking text or tool output: only what kind of step runs now.
 */
export function botStep(
  items: ReadonlyArray<{ readonly item: BotStepItem }>,
  activeRunId: RunId | null,
): BotStep | null {
  if (activeRunId === null) return null;
  let latest: BotStepItem | undefined;
  let liveSubagent: BotStepItem | undefined;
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
  if (latest === undefined) return BOT_STEP.thinking;
  if (latest.type === "assistant_message" && latest.streaming === true) {
    return (latest.text ?? "").trim() === "" ? BOT_STEP.thinking : BOT_STEP.writing;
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
  if (latest.type === "web_search") return BOT_STEP.searching;
  if (latest.toolSurface === "browser") return BOT_STEP.browsing;
  switch (latest.type) {
    case "file_search":
      return BOT_STEP.reading;
    case "file_change":
      return BOT_STEP.editing;
    case "command_execution":
      return typeof latest.input === "string" && commandOnlyLooks(latest.input)
        ? BOT_STEP.reading
        : BOT_STEP.running;
    case "dynamic_tool":
      return dynamicToolStep(latest.toolName, latest.input);
    default:
      return BOT_STEP.thinking;
  }
}

/** `botStep` in the kinds a server sends; null too while the reply streams into its own bubble. */
export function botChatActivity(
  items: ReadonlyArray<{ readonly item: BotStepItem }>,
  activeRunId: RunId | null,
): BotChatActivity | null {
  const step = botStep(items, activeRunId);
  if (step === null || step.kind === "writing") return null;
  return step.kind === "waiting" ? step : BOT_CHAT_ACTIVITY[step.kind];
}
