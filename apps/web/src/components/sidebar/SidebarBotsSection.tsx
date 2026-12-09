import { useNavigate, useParams } from "@tanstack/react-router";
import { T, useGT, Var } from "gt-react";
import { PlusIcon } from "lucide-react";
import { useState } from "react";

import { cn } from "~/lib/utils";
import { type EnvironmentBot, openBotDialog, useEnvironmentBots } from "../../state/bots";
import { buildThreadRouteParams } from "../../threadRoutes";
import { useUiStateStore } from "../../uiStateStore";
import { useBotEnvironments } from "../bots/BotDialogs";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { useBotPresence } from "../bots/useBotPresence";
import { useStartBotMaker } from "../bots/useStartBotMaker";
import { Button } from "../ui/button";
import { CollapsibleSectionHeader } from "../ui/collapsible-section-header";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { useSidebarMobile } from "../ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";

// Stored with the project folders' expansion, under a key no project id can take.
const BOTS_SECTION_KEY = "sidebar-section:bots";

export function SidebarBotsSection() {
  const gt = useGT();
  const bots = useEnvironmentBots();
  const environments = useBotEnvironments();
  const expanded = useUiStateStore((state) => state.projectExpandedById[BOTS_SECTION_KEY] ?? true);
  const setProjectExpanded = useUiStateStore((state) => state.setProjectExpanded);
  const startMaker = useStartBotMaker();
  if (environments.length === 0 && bots.length === 0) return null;
  const makerEnvironment = environments[0];
  return (
    <section aria-label={gt`Bots`} className="mb-1">
      <div className="flex items-center gap-0.5">
        <div className="min-w-0 flex-1">
          <CollapsibleSectionHeader
            expanded={expanded}
            onClick={() => setProjectExpanded(BOTS_SECTION_KEY, !expanded)}
          >
            <T>Bots</T>
          </CollapsibleSectionHeader>
        </div>
        <Menu>
          <MenuTrigger
            render={
              <Button
                size="icon-xs"
                variant="ghost-muted"
                aria-label={gt`New bot`}
                disabled={makerEnvironment === undefined}
              />
            }
          >
            <PlusIcon className="size-3.5" />
          </MenuTrigger>
          <MenuPopup align="end">
            <MenuItem
              onClick={() => {
                if (makerEnvironment !== undefined) void startMaker(makerEnvironment.environmentId);
              }}
            >
              <T>Create with chat</T>
            </MenuItem>
            <MenuItem onClick={() => openBotDialog({ kind: "create" })}>
              <T>Create manually</T>
            </MenuItem>
          </MenuPopup>
        </Menu>
      </div>
      {bots.length === 0 ? null : expanded ? (
        <ul className="flex flex-col gap-px">
          {bots.map((entry) => (
            <BotRow key={`${entry.environmentId}:${entry.bot.id}`} entry={entry} />
          ))}
        </ul>
      ) : (
        <ul className="flex flex-wrap gap-1 px-1.5 py-1">
          {bots.map((entry) => (
            <BotChip key={`${entry.environmentId}:${entry.bot.id}`} entry={entry} />
          ))}
        </ul>
      )}
    </section>
  );
}

function useOpenBot(entry: EnvironmentBot) {
  const navigate = useNavigate();
  const { isMobile, setOpenMobile } = useSidebarMobile();
  return () => {
    if (isMobile) setOpenMobile(false);
    void navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams({
        environmentId: entry.environmentId,
        threadId: entry.bot.threadId,
      }),
    });
  };
}

function useIsOpen(entry: EnvironmentBot) {
  const params = useParams({ strict: false });
  return params.environmentId === entry.environmentId && params.threadId === entry.bot.threadId;
}

function UnreadBadge({
  count,
  className,
}: {
  readonly count: number;
  readonly className?: string;
}) {
  if (count === 0) return null;
  return (
    <span
      className={cn(
        "inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-2xs font-medium tabular-nums leading-none text-primary-foreground",
        className,
      )}
    >
      {count > 99 ? "99+" : count}
    </span>
  );
}

function BotRow({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount } = useBotPresence(entry, { hovered });
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  return (
    <li>
      <button
        type="button"
        onClick={open}
        onPointerEnter={() => setHovered(true)}
        onPointerLeave={() => setHovered(false)}
        aria-current={active ? "page" : undefined}
        aria-label={
          unreadCount > 0
            ? gt`${{ name: entry.bot.name }}, ${{ count: unreadCount }} new`
            : entry.bot.name
        }
        className={cn(
          "flex h-10 w-full cursor-pointer items-center gap-2 rounded-md px-2 text-left text-sm text-sidebar-foreground hover:bg-sidebar-row-hover",
          active && "bg-sidebar-row-selected font-medium",
        )}
      >
        <BotPetAvatar pet={pet} state={state} size={32} animate={hovered || reacting} />
        <span className="min-w-0 flex-1 truncate">
          <Var>{entry.bot.name}</Var>
        </span>
        <UnreadBadge count={unreadCount} />
      </button>
    </li>
  );
}

function BotChip({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount } = useBotPresence(entry, { hovered });
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  return (
    <li>
      <Tooltip>
        <TooltipTrigger
          render={
            <button
              type="button"
              onClick={open}
              onPointerEnter={() => setHovered(true)}
              onPointerLeave={() => setHovered(false)}
              aria-current={active ? "page" : undefined}
              aria-label={
                unreadCount > 0
                  ? gt`${{ name: entry.bot.name }}, ${{ count: unreadCount }} new`
                  : entry.bot.name
              }
              className={cn(
                "relative flex size-10 cursor-pointer items-center justify-center rounded-md hover:bg-sidebar-row-hover",
                active && "bg-sidebar-row-selected",
              )}
            />
          }
        >
          <BotPetAvatar pet={pet} state={state} size={36} animate={hovered || reacting} />
          <UnreadBadge count={unreadCount} className="absolute -top-0.5 -right-0.5" />
        </TooltipTrigger>
        <TooltipPopup side="right">{entry.bot.name}</TooltipPopup>
      </Tooltip>
    </li>
  );
}
