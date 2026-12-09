import { useNavigate, useParams } from "@tanstack/react-router";
import { T, useGT, Var } from "gt-react";
import { PlusIcon } from "lucide-react";
import { type CSSProperties, useState } from "react";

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
        // Each pet tucks under the one to its left; the start padding offsets the first one's overlap.
        <ul className="isolate flex flex-wrap gap-y-2 py-2 ps-4 pe-1.5">
          {bots.map((entry, index) => (
            <BotStackPet
              key={`${entry.environmentId}:${entry.bot.id}`}
              entry={entry}
              layer={bots.length - index}
            />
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
        // Matches the thread rows' hover, open and focus treatment.
        className={cn(
          "flex h-10 w-full cursor-pointer items-center gap-2 rounded-md px-2 text-left text-sm text-sidebar-foreground outline-none select-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
          active
            ? "bg-sidebar-row-active light:ring-1 light:ring-inset light:ring-sidebar-border/70"
            : "hover:bg-sidebar-row-hover",
        )}
      >
        <BotPetAvatar pet={pet} state={state} size={32} animate={hovered || reacting} hugBody />
        <span className="min-w-0 flex-1 truncate">
          <Var>{entry.bot.name}</Var>
        </span>
        <UnreadBadge count={unreadCount} />
      </button>
    </li>
  );
}

/** One pet in the collapsed stack: no tile behind it, a dot under the open bot. */
function BotStackPet({ entry, layer }: { readonly entry: EnvironmentBot; readonly layer: number }) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount } = useBotPresence(entry, { hovered });
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  return (
    <li
      // Earlier pets sit on top; the one under the pointer or focus rises above all of them.
      className="relative -ms-2.5 flex z-(--stack-layer) hover:z-50 has-[:focus-visible]:z-50"
      style={{ "--stack-layer": layer } as CSSProperties}
    >
      <Tooltip>
        <TooltipTrigger
          render={
            <button
              type="button"
              onClick={open}
              onPointerEnter={() => setHovered(true)}
              onPointerLeave={() => setHovered(false)}
              onFocus={() => setHovered(true)}
              onBlur={() => setHovered(false)}
              aria-current={active ? "page" : undefined}
              aria-label={
                unreadCount > 0
                  ? gt`${{ name: entry.bot.name }}, ${{ count: unreadCount }} new`
                  : entry.bot.name
              }
              className="relative flex cursor-pointer rounded-full outline-none transition-transform duration-150 ease-out hover:-translate-y-0.5 hover:scale-110 focus-visible:-translate-y-0.5 focus-visible:scale-110 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring motion-reduce:transition-none"
            />
          }
        >
          <BotPetAvatar pet={pet} state={state} size={32} animate={hovered || reacting} />
          <UnreadBadge count={unreadCount} className="absolute -top-1 -right-1.5" />
        </TooltipTrigger>
        <TooltipPopup side="top">{entry.bot.name}</TooltipPopup>
      </Tooltip>
      {active ? (
        <span
          aria-hidden
          className="pointer-events-none absolute -bottom-1.5 left-1/2 size-1 -translate-x-1/2 rounded-full bg-primary"
        />
      ) : null}
    </li>
  );
}
