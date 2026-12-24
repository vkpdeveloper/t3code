import type { OrchestrationV2ConversationMessage } from "@t3tools/contracts/orchestrationV2";

import {
  type BotSessionWake,
  describeWakes,
  isActionableWake,
  type WakeSession,
} from "./sessionWatch.ts";

/** Where a tag came from, as the bot reads it. */
export interface TaggedThread {
  readonly threadId: string;
  readonly title: string;
  /** The thread's machine, for one not on the bot's. */
  readonly machine?: string | undefined;
  /** Set when the bot reaches that machine over its link and can read the thread there. */
  readonly environmentId?: string | undefined;
  /** The thread's latest messages, for a bot whose machine cannot read it. */
  readonly excerpt?: string | undefined;
}

const ANSWER_HOW =
  "Answer with `bot_reply_in_thread`: the user reads it in that session, its agent does not. Add `send` only when they want you to tell its agent something, and `watch: true` (with their `goal`, if they gave one) when they want you to watch it; you then report in your own chat. Keep the answer short; for a watch, one line saying you are watching is enough.";

/** The prompt a tag puts in the bot's thread. */
export function tagPrompt(input: { readonly thread: TaggedThread; readonly text: string }) {
  const { thread } = input;
  const where = thread.machine === undefined ? "" : ` on ${thread.machine}`;
  const subject = `The user tagged you in the session "${thread.title}"${where} (thread ${thread.threadId}${
    thread.environmentId === undefined ? "" : `, environmentId ${thread.environmentId}`
  }):`;
  const read =
    thread.excerpt === undefined
      ? `Read it with \`t3_thread_read\`${thread.environmentId === undefined ? "" : " (with that environmentId)"} if you need more than their words.`
      : `You cannot reach that machine; its latest messages:\n\n${thread.excerpt}`;
  return `${subject}\n\n${input.text}\n\n${read}\n\n${ANSWER_HOW}`;
}

const EXCERPT_MESSAGES = 6;
const EXCERPT_MESSAGE_MAX_LENGTH = 1_500;

/** The thread's latest exchanges as a bot on another machine reads them with its tag. */
export function threadExcerpt(
  messages: ReadonlyArray<Pick<OrchestrationV2ConversationMessage, "role" | "text" | "streaming">>,
) {
  const lines = messages
    .filter((message) => message.role !== "system" && message.text.trim() !== "")
    .slice(-EXCERPT_MESSAGES)
    .map((message) => {
      const text = message.text.trim();
      const clipped =
        text.length > EXCERPT_MESSAGE_MAX_LENGTH
          ? `${text.slice(0, EXCERPT_MESSAGE_MAX_LENGTH - 1)}…`
          : text;
      return `${message.role === "user" ? "User" : "Agent"}${message.streaming ? " (still writing)" : ""}: ${clipped}`;
    });
  return lines.length === 0 ? "(No messages yet.)" : lines.join("\n\n");
}

/**
 * What a linked machine's bot hears when a session it watches from there changes. Its machine
 * cannot reach the session, so it only tells the user.
 */
export function linkedWatchWakeText(input: {
  readonly session: WakeSession;
  readonly wakes: ReadonlyArray<BotSessionWake>;
  readonly goal: string | null;
}) {
  const what = describeWakes(input.session, input.wakes);
  const ended = input.wakes.some(endsLinkedWatch);
  const next = !input.wakes.some(isActionableWake)
    ? "Tell the user only if they are waiting on it; otherwise call `bot_stay_quiet` and end the turn."
    : `You watch it for the user, but cannot read or act in it from your machine: tell them in a line or two what happened${input.goal === null ? "" : " and whether it meets their goal"}.${ended ? " This ends your watch of it." : ""}`;
  return `${what} ${next}${input.goal === null ? "" : `\n\nTheir goal:\n${input.goal}`}`;
}

/** A run that ended ends a linked machine's watch: that bot cannot follow it up from there. */
export const endsLinkedWatch = (wake: BotSessionWake) =>
  wake.kind === "finished" || wake.kind === "failed" || wake.kind === "stopped";
