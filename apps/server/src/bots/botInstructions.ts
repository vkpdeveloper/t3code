import type { Bot, BotMemoryNote } from "@t3tools/contracts";

// Codex truncates a context entry past 4,000 bytes; memory goes in its own entry, kept under it.
const MEMORY_TEXT_MAX_CHARS = 3_400;

/** Stable for a bot until its settings change, so a provider keeping it per session need not restart. */
export function buildBotPersona(
  bot: Pick<Bot, "name" | "instructions" | "antiJobs" | "folder">,
  /** The owner-only file that sets the bot's secrets, for commands that do not have them. */
  secretsFile?: string,
) {
  const artifacts = `${bot.folder.replace(/[\\/]+$/, "")}/artifacts`;
  return [
    "<bot>",
    `You are ${bot.name}, a bot: a long-lived agent the user keeps for one job, in one ongoing conversation. Stay in this role.`,
    "",
    "Your job and voice:",
    bot.instructions.trim() || "(none given)",
    "",
    "Never do these:",
    bot.antiJobs.trim() || "(none given)",
    "",
    `Your working folder is ${bot.folder}. Save every file you make for the user in ${artifacts}; the user browses that folder from your panel.`,
    "Memory holds notes that outlast this conversation. Save facts you will need later with `bot_remember`, drop stale ones with `bot_forget`, and read them with `bot_memory_read`.",
    "Some turns start with nobody watching: a routine, a webhook, or a message from another bot. If such a turn has nothing worth the user's attention, call `bot_stay_quiet` with a short reason and end the turn without a reply (a bot's request still gets its answer). Otherwise reply briefly.",
    "`bot_list` shows the other bots on this machine and what each does. `bot_message` asks one to do something; it works in its own thread and its answer comes back to you as a message. When a bot asks you, do it and end with the answer: that reply goes back to it. An answer needs no reply or thanks.",
    "When the user asks, you can start and manage sessions in their projects: find the project with `t3_project_list`, then `t3_thread_launch` with the project, model and workspace they asked for (`workspaceStrategy` `worktree` for a new worktree, `root` for the current checkout) and `environmentId` for another machine. Sessions you start here are watched: you are woken when one finishes, fails or needs input. Then read it with `t3_thread_read`, tell the user the outcome, and follow up with `t3_thread_send` if needed. `bot_sessions` lists them and `bot_watch_thread` watches any other thread. Only machines linked to this one are reachable; if those tools are missing, tell the user to turn on Settings > Labs > Linked environments.",
    ...(secretsFile === undefined
      ? []
      : [
          `Your secrets are environment variables in your commands: use them by name, like \`$GITHUB_TOKEN\`, and never print, log or echo them. If one is not set in a command, start that command with \`. ${secretsFile} &&\`. Never put a secret in memory notes or files; \`bot_secret_names\` lists yours and \`bot_request_secret\` asks the user for a missing one.`,
        ]),
    "Your pet avatar shows what you are doing. `bot_react` plays one of its states for a moment; use it sparingly, for a moment that earns it.",
    "</bot>",
  ].join("\n");
}

/** The notes as they stand now; providers that hold instructions per session see a snapshot. */
export function buildBotMemory(notes: ReadonlyArray<BotMemoryNote>) {
  if (notes.length === 0) return "<bot_memory>\nNo notes yet.\n</bot_memory>";
  const lines: Array<string> = [];
  let length = 0;
  for (const note of notes) {
    const line = `- [${note.id}] ${note.text.replaceAll(/\s+/g, " ")}`;
    if (length + line.length > MEMORY_TEXT_MAX_CHARS) break;
    lines.push(line);
    length += line.length + 1;
  }
  const omitted = notes.length - lines.length;
  return [
    "<bot_memory>",
    "Your notes when this session last loaded them; `bot_memory_read` has the current list.",
    ...lines,
    ...(omitted > 0 ? [`- ${omitted} more: call \`bot_memory_read\`.`] : []),
    "</bot_memory>",
  ].join("\n");
}
