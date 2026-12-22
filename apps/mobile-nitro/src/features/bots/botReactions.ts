import { useAtomValue } from "@effect/atom-react";
import {
  BOT_REACTION_QUICK_EMOJIS,
  type BotMessageReactionPill,
  type BotMessageReactionTarget,
  createBotMessageReactionAtoms,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { msg } from "gt-i18n";
import { Platform } from "nitro-ui-core";

import type { MessageResolver } from "../../i18n/messages.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import type { MenuEntry } from "../../ui/ContextMenu.tsx";
import { impactHaptic } from "../../ui/uikit.ts";
import { alertBotFailure } from "./botFailureAlert.ts";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);

const canReactAtom = (target: BotMessageReactionTarget) =>
  serverEnvironment.reactToBotMessage.permissionAtom(target.environmentId);

/** Who left a reaction, in words. */
export function reactionAuthor(
  pill: BotMessageReactionPill,
  entry: EnvironmentBot,
  m: MessageResolver,
): string {
  if (!pill.byUser) return entry.bot.name;
  return pill.byBot ? m(msg`You and ${{ name: entry.bot.name }}`) : m(msg("You"));
}

/** Leaves the user's `emoji` on a message of a bot's chat, or takes it back. */
export async function pickBotReaction(
  entry: EnvironmentBot,
  target: BotMessageReactionTarget,
  emoji: string,
  m: MessageResolver,
): Promise<void> {
  impactHaptic();
  const pills = appAtomRegistry.get(reactionAtoms.messageReactionsAtom(target));
  const result = await runAtomCommand(appAtomRegistry, serverEnvironment.reactToBotMessage, {
    environmentId: target.environmentId,
    input: {
      botId: entry.bot.id,
      threadId: target.threadId,
      messageId: target.messageId,
      emoji,
      on: pills.find((pill) => pill.emoji === emoji)?.byUser !== true,
    },
  });
  alertBotFailure(m(msg("Could not react")), result, m);
}

/** The reactions on one message of a bot's chat, and whether this session can add to them. */
export function useBotReactions(target: BotMessageReactionTarget) {
  return {
    pills: useAtomValue(reactionAtoms.messageReactionsAtom(target)),
    canReact: useAtomValue(canReactAtom(target)),
  };
}

const REACTION_PREFIX = "react:";
const MORE_REACTIONS = `${REACTION_PREFIX}more`;

/** The menu's row of quick emoji, read as it opens; empty without leave to react. */
export function reactionMenuEntries(
  target: BotMessageReactionTarget,
  m: MessageResolver,
): ReadonlyArray<MenuEntry> {
  if (!appAtomRegistry.get(canReactAtom(target))) return [];
  const pills = appAtomRegistry.get(reactionAtoms.messageReactionsAtom(target));
  const more = { id: MORE_REACTIONS, title: m(msg("More reactions")), systemImage: "face.smiling" };
  // iOS fits six in a row and scrolls the rest out of sight, so there the picker gets its own line.
  const moreInRow = Platform.OS !== "ios";
  return [
    {
      id: "reactions",
      title: m(msg("Reactions")),
      palette: true,
      children: [
        ...BOT_REACTION_QUICK_EMOJIS.map((emoji) => ({
          id: `${REACTION_PREFIX}${emoji}`,
          title: emoji,
          on: pills.some((pill) => pill.emoji === emoji && pill.byUser),
        })),
        ...(moreInRow ? [more] : []),
      ],
    },
    ...(moreInRow ? [] : [more]),
  ];
}

/** The emoji a menu entry stands for, `"more"` for the picker, or null for another entry. */
export function menuReaction(id: string): { readonly emoji: string } | "more" | null {
  if (id === MORE_REACTIONS) return "more";
  return id.startsWith(REACTION_PREFIX) ? { emoji: id.slice(REACTION_PREFIX.length) } : null;
}
