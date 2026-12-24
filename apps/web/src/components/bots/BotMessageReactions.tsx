import { useAtomValue } from "@effect/atom-react";
import {
  BOT_REACTION_MORE_EMOJIS,
  BOT_REACTION_QUICK_EMOJIS,
  type BotMessageReactionPill,
  createBotMessageReactionAtoms,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { MessageId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { useGT, useMessages } from "gt-react";
import { PlusIcon, SmilePlusIcon } from "~/lib/icons";
import { useState, type ReactNode, type RefObject } from "react";

import { cn } from "~/lib/utils";
import { environmentBotsAtom, type EnvironmentBot } from "../../state/botEntries";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "../ui/popover";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure } from "./botFailureToast";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);

// Hangs off a bubble's bottom edge; the bubble makes room below itself for it (`data-bubble-tapback`).
const TAPBACK =
  "absolute -bottom-3 inline-flex h-6 items-center gap-0.5 rounded-full bg-background px-1.5 text-sm leading-none shadow-sm ring-1 ring-border";

// One atom per thread, so a row re-renders only when its thread's bot changes.
const threadBotAtom = Atom.family((key: string) =>
  Atom.make(
    (get) =>
      get(environmentBotsAtom).find(
        (entry) =>
          threadKey({ environmentId: entry.environmentId, threadId: entry.bot.threadId }) === key,
      ) ?? null,
  ).pipe(Atom.withLabel(`web-thread-bot:${key}`)),
);

// The user's emoji on one message: what is there, and toggling one on or off.
function useReactToBotMessage(
  entry: EnvironmentBot,
  threadRef: ScopedThreadRef,
  messageId: MessageId,
) {
  const gt = useGT();
  const m = useMessages();
  const pills = useAtomValue(
    reactionAtoms.messageReactionsAtom({
      environmentId: threadRef.environmentId,
      threadId: threadRef.threadId,
      messageId,
    }),
  );
  const canReact = useAtomValue(
    serverEnvironment.reactToBotMessage.permissionAtom(threadRef.environmentId),
  );
  const reactToMessage = useAtomCommand(serverEnvironment.reactToBotMessage);
  const pick = async (emoji: string) => {
    const existing = pills.find((pill) => pill.emoji === emoji);
    const result = await reactToMessage({
      environmentId: threadRef.environmentId,
      input: {
        botId: entry.bot.id,
        threadId: threadRef.threadId,
        messageId,
        emoji,
        on: existing?.byUser !== true,
      },
    });
    toastBotFailure(gt`Could not react`, result, m);
  };
  const chosen = new Set(pills.filter((pill) => pill.byUser).map((pill) => pill.emoji));
  return { pills, chosen, canReact, pick };
}

/** Who reacted with what, in words. */
function useReactionLabel(entry: EnvironmentBot) {
  const gt = useGT();
  const who = (pill: BotMessageReactionPill) =>
    pill.byUser && pill.byBot
      ? gt`You and ${{ name: entry.bot.name }}`
      : pill.byUser
        ? gt`You`
        : entry.bot.name;
  return (pills: ReadonlyArray<BotMessageReactionPill>) =>
    pills.map((pill) => gt`${{ name: who(pill) }} reacted ${{ emoji: pill.emoji }}`).join(", ");
}

/** The add-reaction button alone, for a bubble's hover actions; nothing outside a bot's chat. */
export function BotMessageReactButton({
  threadRef,
  messageId,
  anchor,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  /** The bubble the bar floats over. */
  readonly anchor: RefObject<HTMLElement | null>;
}) {
  const entry = useAtomValue(threadBotAtom(threadKey(threadRef)));
  if (entry === null) return null;
  return (
    <BotMessageReactButtonFor
      entry={entry}
      threadRef={threadRef}
      messageId={messageId}
      anchor={anchor}
    />
  );
}

function BotMessageReactButtonFor({
  entry,
  threadRef,
  messageId,
  anchor,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  readonly anchor: RefObject<HTMLElement | null>;
}) {
  const gt = useGT();
  const { chosen, canReact, pick } = useReactToBotMessage(entry, threadRef, messageId);
  if (!canReact) return null;
  return (
    <ReactionBar anchor={anchor} chosen={chosen} onPick={(emoji) => void pick(emoji)}>
      <PopoverTrigger
        render={<Button variant="ghost-muted" size="icon-xs-pill" aria-label={gt`Add reaction`} />}
      >
        <SmilePlusIcon />
      </PopoverTrigger>
    </ReactionBar>
  );
}

/**
 * Reactions on a bot's reply, on its bubble's bottom corner; clicking them opens the reaction
 * bar. Place it inside the bubble. Renders nothing in any other thread.
 */
export function BotReplyTapback({
  threadRef,
  messageId,
  anchor,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  /** The bubble the bar floats over. */
  readonly anchor: RefObject<HTMLElement | null>;
}) {
  const entry = useAtomValue(threadBotAtom(threadKey(threadRef)));
  if (entry === null) return null;
  return (
    <BotReplyTapbackFor entry={entry} threadRef={threadRef} messageId={messageId} anchor={anchor} />
  );
}

function BotReplyTapbackFor({
  entry,
  threadRef,
  messageId,
  anchor,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  readonly anchor: RefObject<HTMLElement | null>;
}) {
  const label = useReactionLabel(entry);
  const { pills, chosen, canReact, pick } = useReactToBotMessage(entry, threadRef, messageId);
  if (pills.length === 0) return null;
  // Without leave to react, the badge still names who reacted on hover, but opens nothing.
  if (!canReact) {
    return (
      <SharedTooltipTrigger
        render={
          <span
            role="img"
            aria-label={label(pills)}
            data-bubble-tapback=""
            className={cn(TAPBACK, "start-3")}
          />
        }
        label={label(pills)}
      >
        <TapbackEmoji pills={pills} />
      </SharedTooltipTrigger>
    );
  }
  const badge = (
    <button
      type="button"
      aria-label={label(pills)}
      data-bubble-tapback=""
      className={cn(TAPBACK, "start-3 transition-transform hover:scale-105")}
    />
  );
  return (
    <ReactionBar anchor={anchor} chosen={chosen} onPick={(emoji) => void pick(emoji)}>
      <SharedTooltipTrigger render={<PopoverTrigger render={badge} />} label={label(pills)}>
        <TapbackEmoji pills={pills} />
      </SharedTooltipTrigger>
    </ReactionBar>
  );
}

/**
 * Reactions on the user's own message in a bot's chat, as a tapback: just the emoji, on the
 * bubble's corner, with who reacted in the tooltip. Renders nothing in any other thread.
 */
export function BotMessageTapback({
  threadRef,
  messageId,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
}) {
  const entry = useAtomValue(threadBotAtom(threadKey(threadRef)));
  if (entry === null) return null;
  return <BotMessageTapbackFor entry={entry} threadRef={threadRef} messageId={messageId} />;
}

function BotMessageTapbackFor({
  entry,
  threadRef,
  messageId,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
}) {
  const label = useReactionLabel(entry);
  const pills = useAtomValue(
    reactionAtoms.messageReactionsAtom({
      environmentId: threadRef.environmentId,
      threadId: threadRef.threadId,
      messageId,
    }),
  );
  if (pills.length === 0) return null;
  return (
    <SharedTooltipTrigger
      render={
        <span
          role="img"
          aria-label={label(pills)}
          data-bubble-tapback=""
          className={cn(TAPBACK, "-start-2")}
        />
      }
      label={label(pills)}
    >
      <TapbackEmoji pills={pills} />
    </SharedTooltipTrigger>
  );
}

function TapbackEmoji({ pills }: { readonly pills: ReadonlyArray<BotMessageReactionPill> }) {
  return pills.map((pill) => (
    <span key={pill.emoji} aria-hidden>
      {pill.emoji}
    </span>
  ));
}

/**
 * The reaction bar a trigger opens: the quick emoji in a pill with a plus for the rest, as in a
 * messenger. The user's own picks are marked, and picking one again takes it off.
 */
function ReactionBar({
  anchor,
  chosen,
  onPick,
  children,
}: {
  readonly anchor: RefObject<HTMLElement | null>;
  readonly chosen: ReadonlySet<string>;
  readonly onPick: (emoji: string) => void;
  /** The `PopoverTrigger`. */
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const [open, setOpen] = useState(false);
  const [more, setMore] = useState(false);
  const pick = (emoji: string) => {
    setOpen(false);
    onPick(emoji);
  };
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setMore(false);
      }}
    >
      {children}
      <PopoverPopup
        anchor={anchor}
        side="top"
        align="start"
        sideOffset={6}
        padding="none"
        shape={more ? "default" : "pill"}
        aria-label={gt`Reactions`}
      >
        {more ? (
          <div className="grid grid-cols-8 gap-0.5 p-1.5">
            {[...BOT_REACTION_QUICK_EMOJIS, ...BOT_REACTION_MORE_EMOJIS].map((emoji) => (
              <EmojiCell key={emoji} emoji={emoji} chosen={chosen.has(emoji)} onPick={pick} />
            ))}
          </div>
        ) : (
          <div className="flex items-center gap-0.5 p-1">
            {BOT_REACTION_QUICK_EMOJIS.map((emoji) => (
              <EmojiCell key={emoji} emoji={emoji} chosen={chosen.has(emoji)} onPick={pick} />
            ))}
            <Button
              variant="ghost-muted"
              size="icon-sm-pill"
              aria-label={gt`More reactions`}
              onClick={() => setMore(true)}
            >
              <PlusIcon />
            </Button>
          </div>
        )}
      </PopoverPopup>
    </Popover>
  );
}

function EmojiCell({
  emoji,
  chosen,
  onPick,
}: {
  readonly emoji: string;
  readonly chosen: boolean;
  readonly onPick: (emoji: string) => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={chosen}
      onClick={() => onPick(emoji)}
      className="flex size-9 items-center justify-center rounded-full text-xl transition-transform hover:scale-115 hover:bg-accent focus-visible:bg-accent focus-visible:outline-none aria-pressed:bg-primary/15"
    >
      {emoji}
    </button>
  );
}
