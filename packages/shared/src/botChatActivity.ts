import type { RunId } from "@t3tools/contracts/baseSchemas";
import {
  isOrchestrationV2WorkActive,
  type OrchestrationV2TurnItem,
} from "@t3tools/contracts/orchestrationV2";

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
