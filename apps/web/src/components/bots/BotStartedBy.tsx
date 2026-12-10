import type { ScopedThreadRef } from "@t3tools/contracts";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { Link } from "@tanstack/react-router";
import { T, useGT, Var } from "gt-react";

import { type EnvironmentBot, useBotSessionOwner } from "../../state/bots";
import { buildThreadRouteParams } from "../../threadRoutes";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

function OwnerAvatar({ owner, size }: { readonly owner: EnvironmentBot; readonly size: number }) {
  const pet = useBotPet(owner.environmentId, owner.bot.pet);
  return <BotPetAvatar pet={pet} state="idle" size={size} />;
}

/** "Started by <bot>" in a thread's header, linking to the bot, for a session a bot started. */
export function BotStartedByTag({ threadRef }: { readonly threadRef: ScopedThreadRef }) {
  const owner = useBotSessionOwner(threadRef);
  if (owner === null) return null;
  return (
    <Link
      to="/$environmentId/$threadId"
      params={buildThreadRouteParams(scopeThreadRef(owner.environmentId, owner.bot.threadId))}
      className="inline-flex shrink-0 items-center gap-1 rounded-sm px-1 text-xs text-muted-foreground hover:text-foreground"
    >
      <OwnerAvatar owner={owner} size={16} />
      <T>
        Started by <Var>{owner.bot.name}</Var>
      </T>
    </Link>
  );
}

/** The bot's still avatar before a thread row's title; the row itself opens the thread. */
export function BotStartedByMark({ threadRef }: { readonly threadRef: ScopedThreadRef }) {
  const gt = useGT();
  const owner = useBotSessionOwner(threadRef);
  if (owner === null) return null;
  const label = gt`Started by ${{ name: owner.bot.name }}`;
  return (
    <Tooltip>
      <TooltipTrigger
        render={<span role="img" aria-label={label} className="me-1 inline-flex align-middle" />}
      >
        <OwnerAvatar owner={owner} size={14} />
      </TooltipTrigger>
      <TooltipPopup side="right">{label}</TooltipPopup>
    </Tooltip>
  );
}
