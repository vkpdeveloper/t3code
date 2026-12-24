import type { EnvironmentId, MessageId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotMessageReaction, BotMessageReactionsResult } from "@t3tools/contracts/bot";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import { sameData } from "./sameData.ts";

/** The emoji offered first when reacting to a bot's message. */
export const BOT_REACTION_QUICK_EMOJIS = ["👍", "❤️", "😂", "😮", "🙏", "🔥"] as const;

/** The rest of the picker, after the quick row. */
export const BOT_REACTION_MORE_EMOJIS = [
  "😀",
  "😊",
  "😍",
  "🥰",
  "😎",
  "🤔",
  "😅",
  "🤣",
  "😢",
  "😭",
  "😡",
  "🤯",
  "😴",
  "🥳",
  "🤩",
  "😬",
  "👏",
  "🙌",
  "👀",
  "💪",
  "🤝",
  "✌️",
  "👌",
  "🫡",
  "✅",
  "❌",
  "⚠️",
  "💯",
  "✨",
  "🎉",
  "🚀",
  "💡",
  "🐛",
  "🛠️",
  "📌",
  "⏳",
  "☕",
  "🍕",
  "💀",
  "🤷",
] as const;

/** One emoji under a message, and who put it there. */
export interface BotMessageReactionPill {
  readonly emoji: string;
  readonly byUser: boolean;
  readonly byBot: boolean;
}

const EMPTY_PILLS: ReadonlyArray<BotMessageReactionPill> = [];

/** A message's reactions as pills, one per emoji, in the order they first appeared. */
export function botMessageReactionPills(
  reactions: ReadonlyArray<BotMessageReaction>,
  messageId: MessageId,
): ReadonlyArray<BotMessageReactionPill> {
  const pills = new Map<string, { byUser: boolean; byBot: boolean }>();
  for (const reaction of reactions) {
    if (reaction.messageId !== messageId) continue;
    const pill = pills.get(reaction.emoji) ?? { byUser: false, byBot: false };
    pills.set(reaction.emoji, {
      byUser: pill.byUser || reaction.by === "user",
      byBot: pill.byBot || reaction.by === "bot",
    });
  }
  if (pills.size === 0) return EMPTY_PILLS;
  return [...pills].map(([emoji, by]) => ({ emoji, ...by }));
}

export interface BotMessageReactionTarget {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
}

// Ids are free-form, so the delimiter is one none can hold.
const targetKey = (target: BotMessageReactionTarget) =>
  `${target.environmentId}\u0000${target.threadId}\u0000${target.messageId}`;

/**
 * Reactions per message in a bot's thread. One subscription per thread feeds every message, and
 * each message's atom keeps its pills while other messages change, so only that row re-renders.
 */
export function createBotMessageReactionAtoms(input: {
  readonly botMessageReactions: (target: {
    readonly environmentId: EnvironmentId;
    readonly input: { readonly threadId: ThreadId };
  }) => Atom.Atom<AsyncResult.AsyncResult<BotMessageReactionsResult, unknown>>;
}) {
  const family = Atom.family((key: string) => {
    const [environmentId, threadId, messageId] = key.split("\u0000") as [
      EnvironmentId,
      ThreadId,
      MessageId,
    ];
    let previous = EMPTY_PILLS;
    return Atom.make((get) => {
      const result = Option.getOrUndefined(
        AsyncResult.value(get(input.botMessageReactions({ environmentId, input: { threadId } }))),
      );
      const next = botMessageReactionPills(result?.reactions ?? [], messageId);
      if (!sameData(next, previous)) previous = next;
      return previous;
    }).pipe(Atom.withLabel(`bot-message-reactions:${key}`));
  });
  return {
    messageReactionsAtom: (target: BotMessageReactionTarget) => family(targetKey(target)),
  };
}
