import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { useGT, useMessages } from "gt-react";
import { XIcon } from "~/lib/icons";
import { useState } from "react";

import { cn } from "../../lib/utils";
import { useEnvironmentBots } from "../../state/bots";
import { useBotThreadNotes } from "../../state/botTags";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { ThreadDetailsSection } from "../chat/ThreadDetailsSection";
import {
  THREAD_DETAILS_PANEL_LABEL_CLASS,
  THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS,
} from "../chat/threadDetailsPanelStyles";
import { Button } from "../ui/button";
import { toastBotFailure } from "./botFailureToast";
import { BotGuestAvatar } from "./BotGuestAvatar";

interface BotHere {
  readonly key: string;
  readonly name: string;
  readonly pet: string;
  /** Where its pet loads from; null for a bot on a machine this client does not reach. */
  readonly petEnvironmentId: EnvironmentId | null;
  readonly machine: string | undefined;
  readonly doing: "watching" | "answering";
  readonly goal: string | null;
  /** How the user sends it away; absent while it only answers, which ends on its own. */
  readonly dismiss?: () => Promise<void>;
}

/**
 * The user's bots in this thread: watching it, or answering a tag. Each watch has its way out
 * here, whichever machine the bot is on.
 */
export function BotsHereSection({ threadRef }: { readonly threadRef: ScopedThreadRef }) {
  const gt = useGT();
  const m = useMessages();
  const bots = useEnvironmentBots();
  const { notes, watchers } = useBotThreadNotes(threadRef);
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching);
  const stopWatcher = useAtomCommand(serverEnvironment.stopBotThreadWatcher);
  const canStop = useAtomValue(
    serverEnvironment.stopBotThreadWatcher.permissionAtom(threadRef.environmentId),
  );
  const failed = gt`Could not stop watching`;

  const here: BotHere[] = [];
  for (const { environmentId, bot } of bots) {
    const session = bot.sessions?.find(
      (candidate) =>
        candidate.watching &&
        candidate.threadId === threadRef.threadId &&
        (candidate.environmentId ?? environmentId) === threadRef.environmentId,
    );
    if (session === undefined) continue;
    here.push({
      key: `${environmentId}:${bot.id}`,
      name: bot.name,
      pet: bot.pet,
      petEnvironmentId: environmentId,
      machine: environmentId === threadRef.environmentId ? undefined : session.machine,
      doing: "watching",
      goal: session.goal,
      dismiss: async () => {
        const result = await stopWatching({
          environmentId,
          input: { botId: bot.id, threadId: threadRef.threadId },
        });
        toastBotFailure(failed, result, m);
      },
    });
  }
  for (const watcher of watchers) {
    here.push({
      key: watcher.id,
      name: watcher.bot.name,
      pet: watcher.bot.pet,
      petEnvironmentId: null,
      machine: watcher.bot.machine,
      doing: "watching",
      goal: watcher.goal,
      ...(canStop
        ? {
            dismiss: async () => {
              const result = await stopWatcher({
                environmentId: threadRef.environmentId,
                input: { threadId: threadRef.threadId, watcherId: watcher.id },
              });
              toastBotFailure(failed, result, m);
            },
          }
        : {}),
    });
  }
  for (const note of notes) {
    if (note.author !== "user" || note.status !== "waiting") continue;
    const name = note.bot.name;
    if (here.some((bot) => bot.name === name && bot.machine === note.bot.machine)) continue;
    here.push({
      key: `answering:${note.id}`,
      name,
      pet: note.bot.pet,
      petEnvironmentId: note.bot.machine === undefined ? threadRef.environmentId : null,
      machine: note.bot.machine,
      doing: "answering",
      goal: null,
    });
  }
  if (here.length === 0) return null;
  return (
    <ThreadDetailsSection headingId="thread-details-bots-here-heading" title={gt`Your bots`}>
      <ul className="m-0 list-none p-0">
        {here.map((bot) => (
          <BotHereRow key={bot.key} bot={bot} />
        ))}
      </ul>
    </ThreadDetailsSection>
  );
}

function BotHereRow({ bot }: { readonly bot: BotHere }) {
  const gt = useGT();
  const [busy, setBusy] = useState(false);
  const name = bot.name;
  const detail = [bot.machine, bot.goal]
    .filter((part): part is string => typeof part === "string" && part.length > 0)
    .join(" · ");
  return (
    <li
      className={cn(
        THREAD_DETAILS_PANEL_LOCKED_ROW_CLASS,
        "flex h-auto min-h-8 items-center gap-2 py-1 sm:h-auto",
      )}
    >
      <BotGuestAvatar environmentId={bot.petEnvironmentId} pet={bot.pet} size={18} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className={cn("truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
          {bot.doing === "watching" ? gt`${{ name }} is watching` : gt`${{ name }} is answering`}
        </span>
        {detail === "" ? null : (
          <span className="truncate text-muted-foreground text-xs">{detail}</span>
        )}
      </span>
      {bot.dismiss === undefined ? null : (
        <Button
          size="icon-xs"
          variant="ghost"
          disabled={busy}
          aria-label={gt`Stop ${{ name }} watching`}
          onClick={async () => {
            setBusy(true);
            await bot.dismiss?.();
            setBusy(false);
          }}
        >
          <XIcon aria-hidden />
        </Button>
      )}
    </li>
  );
}
