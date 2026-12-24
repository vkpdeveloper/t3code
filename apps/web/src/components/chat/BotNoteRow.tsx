import type { BotThreadNote } from "@t3tools/contracts/bot";
import { useGT } from "gt-react";
import { use } from "react";

import ChatMarkdown from "../ChatMarkdown";
import { BotGuestAvatar } from "../bots/BotGuestAvatar";
import { MESSAGE_HEADING_LEVEL, MessageAuthorHeading } from "./TimelineRowParts";
import { TimelineRowCtx } from "./timelineRowContext";

/**
 * The user tagging one of their bots, or the bot's answer. Marked as the bot's, so it never reads
 * as the thread's agent; the agent does not see it.
 */
export function BotNoteRow({ note }: { readonly note: BotThreadNote }) {
  const ctx = use(TimelineRowCtx);
  const gt = useGT();
  const name = note.bot.name;
  // A custom pet loads from the bot's own machine, which is the thread's for a bot there.
  const petEnvironment =
    note.bot.machine === undefined ? (ctx.threadRef?.environmentId ?? null) : null;
  const where = note.bot.machine === undefined ? name : `${name} · ${note.bot.machine}`;
  if (note.author === "user") {
    return (
      <div className="flex flex-col items-end gap-1" data-bot-note="user">
        <div className="min-w-0 max-w-[85%] rounded-2xl bg-message px-3.5 py-2.5 text-message-foreground">
          <MessageAuthorHeading>{gt`You, to ${{ name }}`}</MessageAuthorHeading>
          <p className="whitespace-pre-wrap wrap-break-word">{note.text}</p>
        </div>
        <p className="flex items-center gap-1 text-muted-foreground text-xs">
          <BotGuestAvatar environmentId={petEnvironment} pet={note.bot.pet} size={14} />
          {note.status === "waiting"
            ? gt`For ${{ name }} · waiting for an answer`
            : gt`For ${{ name }}`}
        </p>
      </div>
    );
  }
  return (
    <div className="flex min-w-0 items-start gap-2" data-bot-note="bot">
      <BotGuestAvatar
        environmentId={petEnvironment}
        pet={note.bot.pet}
        size={24}
        className="mt-0.5"
      />
      <div className="min-w-0 max-w-[85%] rounded-2xl border border-border/70 bg-foreground/[0.03] px-3.5 py-2.5 text-foreground">
        <MessageAuthorHeading>{name}</MessageAuthorHeading>
        <p className="pb-1 font-medium text-muted-foreground text-xs">
          {gt`${{ where }} · not sent to the agent`}
        </p>
        <ChatMarkdown
          text={note.text}
          cwd={ctx.markdownCwd}
          threadRef={ctx.threadRef ?? undefined}
          headingLevelOffset={MESSAGE_HEADING_LEVEL}
          onRunShellCommand={ctx.onRunShellCommand}
          onImageExpand={ctx.onImageExpand}
        />
      </div>
    </div>
  );
}
