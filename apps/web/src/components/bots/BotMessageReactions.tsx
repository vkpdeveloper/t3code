import { useAtomValue } from "@effect/atom-react";
import {
  BOT_REACTION_MORE_EMOJIS,
  BOT_REACTION_QUICK_EMOJIS,
  type BotMessageReactionPill,
  createBotMessageReactionAtoms,
} from "@t3tools/client-runtime/state/bot-message-reactions";
import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { MessageId, ScopedThreadRef } from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react";
import { SmilePlusIcon } from "lucide-react";
import { useState } from "react";
import { Atom } from "effect/reactivity";

import { cn } from "~/lib/utils";
import { environmentBotsAtom, type EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "../ui/popover";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure } from "./botFailureToast";

const reactionAtoms = createBotMessageReactionAtoms(serverEnvironment);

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

/**
 * Emoji under a message in a bot's own chat, and a hover button to add one. Renders nothing in
 * any other thread, so it can sit under every bubble.
 */
export function BotMessageReactions({
  threadRef,
  messageId,
  canAdd = true,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  /** Shows the add button. */
  readonly canAdd?: boolean;
}) {
  const entry = useAtomValue(threadBotAtom(threadKey(threadRef)));
  if (entry === null) return null;
  return (
    <BotMessageReactionsRow
      entry={entry}
      threadRef={threadRef}
      messageId={messageId}
      canAdd={canAdd}
    />
  );
}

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
  const react = async (emoji: string, on: boolean) => {
    const result = await reactToMessage({
      environmentId: threadRef.environmentId,
      input: { botId: entry.bot.id, threadId: threadRef.threadId, messageId, emoji, on },
    });
    toastBotFailure(gt`Could not react`, result, m);
  };
  const pick = (emoji: string) => {
    const existing = pills.find((pill) => pill.emoji === emoji);
    void react(emoji, existing?.byUser !== true);
  };
  return { pills, canReact, react, pick };
}

/** The add-reaction button alone, for a bubble's hover actions; nothing outside a bot's chat. */
export function BotMessageReactButton({
  threadRef,
  messageId,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
}) {
  const entry = useAtomValue(threadBotAtom(threadKey(threadRef)));
  if (entry === null) return null;
  return <BotMessageReactButtonFor entry={entry} threadRef={threadRef} messageId={messageId} />;
}

function BotMessageReactButtonFor({
  entry,
  threadRef,
  messageId,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
}) {
  const { canReact, pick } = useReactToBotMessage(entry, threadRef, messageId);
  return canReact ? <BotReactionPicker hideUntilHover={false} onPick={pick} /> : null;
}

function BotMessageReactionsRow({
  entry,
  threadRef,
  messageId,
  canAdd,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  readonly canAdd: boolean;
}) {
  const { pills, canReact, react, pick } = useReactToBotMessage(entry, threadRef, messageId);
  const who = useReactionAuthor(entry);
  const showAdd = canAdd && canReact;
  if (pills.length === 0 && !showAdd) return null;
  return (
    <div className="mt-1 flex flex-wrap items-center justify-start gap-1">
      {pills.map((pill) => (
        <button
          key={pill.emoji}
          type="button"
          disabled={!canReact}
          aria-pressed={pill.byUser}
          onClick={() => void react(pill.emoji, !pill.byUser)}
          className={cn(
            "inline-flex h-6 items-center gap-1 rounded-full border px-2 text-xs transition-colors disabled:cursor-default",
            pill.byUser
              ? "border-primary/40 bg-primary/10 text-foreground"
              : "border-border bg-muted/40 text-muted-foreground hover:bg-muted",
          )}
        >
          <span className="text-sm leading-none">{pill.emoji}</span>
          <span className="max-w-28 truncate">{who(pill)}</span>
        </button>
      ))}
      {showAdd ? <BotReactionPicker hideUntilHover={pills.length === 0} onPick={pick} /> : null}
    </div>
  );
}

/** Who left a reaction, in words. */
function useReactionAuthor(entry: EnvironmentBot) {
  const gt = useGT();
  return (pill: BotMessageReactionPill) =>
    pill.byUser && pill.byBot
      ? gt`You and ${{ name: entry.bot.name }}`
      : pill.byUser
        ? gt`You`
        : entry.bot.name;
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
  const gt = useGT();
  const who = useReactionAuthor(entry);
  const pills = useAtomValue(
    reactionAtoms.messageReactionsAtom({
      environmentId: threadRef.environmentId,
      threadId: threadRef.threadId,
      messageId,
    }),
  );
  if (pills.length === 0) return null;
  const label = pills
    .map((pill) => gt`${{ name: who(pill) }} reacted ${{ emoji: pill.emoji }}`)
    .join(", ");
  return (
    <SharedTooltipTrigger
      render={
        <span
          role="img"
          aria-label={label}
          // The bubble makes room below itself for this; see UserTimelineRow.
          data-bubble-tapback=""
          className="absolute -start-2 -bottom-3 inline-flex h-6 items-center gap-0.5 rounded-full bg-background px-1.5 text-sm leading-none shadow-sm ring-1 ring-border"
        />
      }
      label={label}
    >
      {pills.map((pill) => (
        <span key={pill.emoji} aria-hidden>
          {pill.emoji}
        </span>
      ))}
    </SharedTooltipTrigger>
  );
}

/** The add-reaction button and its picker: the quick row, then more on request. */
export function BotReactionPicker({
  hideUntilHover,
  onPick,
}: {
  /** Hidden until its message is hovered; off where the caller already hides it. */
  readonly hideUntilHover: boolean;
  readonly onPick: (emoji: string) => void;
}) {
  const gt = useGT();
  const [open, setOpen] = useState(false);
  const [more, setMore] = useState(false);
  const pick = (emoji: string) => {
    setOpen(false);
    onPick(emoji);
  };
  return (
    <span
      className={cn(
        "inline-flex",
        hideUntilHover &&
          "opacity-0 transition-opacity pointer-coarse:opacity-100 focus-within:opacity-100 group-hover/assistant:opacity-100 group-hover/bot-reply:opacity-100 has-data-popup-open:opacity-100",
      )}
    >
      <Popover
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) setMore(false);
        }}
      >
        <PopoverTrigger
          render={
            <Button variant="ghost-muted" size="icon-xs-pill" aria-label={gt`Add reaction`} />
          }
        >
          <SmilePlusIcon />
        </PopoverTrigger>
        <PopoverPopup side="top" align="start" padding="compact" aria-label={gt`Reactions`}>
          <div className="flex items-center gap-0.5">
            {BOT_REACTION_QUICK_EMOJIS.map((emoji) => (
              <EmojiCell key={emoji} emoji={emoji} onPick={pick} />
            ))}
            <Button
              variant="ghost-muted"
              size="xs"
              aria-expanded={more}
              onClick={() => setMore((value) => !value)}
            >
              {gt`More`}
            </Button>
          </div>
          {more ? (
            <div className="mt-1 grid grid-cols-8 gap-0.5">
              {BOT_REACTION_MORE_EMOJIS.map((emoji) => (
                <EmojiCell key={emoji} emoji={emoji} onPick={pick} />
              ))}
            </div>
          ) : null}
        </PopoverPopup>
      </Popover>
    </span>
  );
}

function EmojiCell({
  emoji,
  onPick,
}: {
  readonly emoji: string;
  readonly onPick: (emoji: string) => void;
}) {
  return (
    <button
      type="button"
      onClick={() => onPick(emoji)}
      className="flex size-8 items-center justify-center rounded-md text-lg hover:bg-accent focus-visible:bg-accent focus-visible:outline-none"
    >
      {emoji}
    </button>
  );
}
