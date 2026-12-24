import { useAtomValue } from "@effect/atom-react";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { Link } from "@tanstack/react-router";
import { T, useGT, useMessages, Var } from "gt-react";
import { ChevronDownIcon, EyeOffIcon, PencilIcon } from "~/lib/icons";
import { useState } from "react";

import type { EnvironmentBot } from "../../state/botEntries";
import { botSessionFor, openBotDialog, useBotSessionOwner } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";
import { toastBotFailure } from "./botFailureToast";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

function OwnerAvatar({ owner, size }: { readonly owner: EnvironmentBot; readonly size: number }) {
  const pet = useBotPet(owner.environmentId, owner.bot.pet);
  return <BotPetAvatar pet={pet} state="idle" size={size} />;
}

const TAG_CLASS =
  "inline-flex shrink-0 items-center gap-1 rounded-sm px-1 text-xs text-muted-foreground hover:text-foreground";

/**
 * "<bot> is watching" in a thread's header while a bot watches it, else "Started by <bot>" for a
 * session a bot started. Either links to the bot.
 */
export function BotStartedByTag({ threadRef }: { readonly threadRef: ScopedThreadRef }) {
  const owner = useBotSessionOwner(threadRef);
  if (owner === null) return null;
  if (botSessionFor(owner, threadRef.threadId)?.watching === true) {
    return <BotWatchedByTag owner={owner} threadRef={threadRef} />;
  }
  return (
    <Link
      to="/$environmentId/$threadId"
      params={buildThreadRouteParams(scopeThreadRef(owner.environmentId, owner.bot.threadId))}
      className={TAG_CLASS}
    >
      <OwnerAvatar owner={owner} size={16} />
      <T>
        Started by <Var>{owner.bot.name}</Var>
      </T>
    </Link>
  );
}

function BotWatchedByTag({
  owner,
  threadRef,
}: {
  readonly owner: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
}) {
  const gt = useGT();
  const m = useMessages();
  const goal = botSessionFor(owner, threadRef.threadId)?.goal ?? null;
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching);
  const canStop = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(owner.environmentId),
  );
  const canEdit = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(owner.environmentId),
  );
  const [stopping, setStopping] = useState(false);
  const onStop = async () => {
    setStopping(true);
    const result = await stopWatching({
      environmentId: owner.environmentId,
      input: { botId: owner.bot.id, threadId: threadRef.threadId },
    });
    setStopping(false);
    toastBotFailure(gt`Could not stop watching`, result, m);
  };
  const actionsLabel = gt`Watch actions`;
  return (
    <span className="inline-flex shrink-0 items-center">
      <Tooltip>
        <TooltipTrigger
          render={
            <Link
              to="/$environmentId/$threadId"
              params={buildThreadRouteParams(
                scopeThreadRef(owner.environmentId, owner.bot.threadId),
              )}
              className={TAG_CLASS}
            />
          }
        >
          <OwnerAvatar owner={owner} size={16} />
          <T>
            <Var>{owner.bot.name}</Var> is watching
          </T>
        </TooltipTrigger>
        <TooltipPopup side="bottom" className="max-w-80 whitespace-pre-wrap">
          {goal ?? gt`No goal. It follows up when the session stops or needs input.`}
        </TooltipPopup>
      </Tooltip>
      <Menu>
        <SharedTooltipTrigger
          render={
            <MenuTrigger
              render={<Button size="icon-xs" variant="ghost-muted" aria-label={actionsLabel} />}
            />
          }
          label={actionsLabel}
          side="bottom"
        >
          <ChevronDownIcon />
        </SharedTooltipTrigger>
        <MenuPopup align="start">
          <MenuItem
            disabled={!canEdit}
            onClick={() => openBotDialog({ kind: "watch", threadRef, botId: owner.bot.id })}
          >
            <PencilIcon />
            {gt`Edit goal`}
          </MenuItem>
          <MenuItem disabled={!canStop || stopping} onClick={() => void onStop()}>
            <EyeOffIcon />
            {gt`Stop watching`}
          </MenuItem>
        </MenuPopup>
      </Menu>
    </span>
  );
}

/** The bot's still avatar before a thread row's title; the row itself opens the thread. */
export function BotStartedByMark({ threadRef }: { readonly threadRef: ScopedThreadRef }) {
  const gt = useGT();
  const owner = useBotSessionOwner(threadRef);
  if (owner === null) return null;
  const label =
    botSessionFor(owner, threadRef.threadId)?.watching === true
      ? gt`${{ name: owner.bot.name }} is watching`
      : gt`Started by ${{ name: owner.bot.name }}`;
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
