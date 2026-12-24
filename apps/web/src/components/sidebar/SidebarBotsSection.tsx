import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { T, useGT, Var } from "gt-react";
import { ChevronRightIcon, PlusIcon } from "~/lib/icons";
import { useState } from "react";

import { cn } from "~/lib/utils";
import type { EnvironmentBot } from "../../state/botEntries";
import {
  type BotSessionState,
  openBotDialog,
  useBotSessionStates,
  useEnvironmentBots,
} from "../../state/bots";
import { useRightPanelStore } from "../../rightPanelStore";
import { buildThreadRouteParams } from "../../threadRoutes";
import { useUiStateStore } from "../../uiStateStore";
import { useBotEnvironments } from "../bots/BotDialogs";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { BotSessionStatusIcon, useBotSessionPhrase } from "../bots/BotSessionPill";
import { BotPetJobMark } from "../bots/pets/PetJobStatus";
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
        <ul className="flex flex-wrap gap-x-2 gap-y-2.5 px-2 py-2">
          {bots.map((entry) => (
            <BotStripPet key={`${entry.environmentId}:${entry.bot.id}`} entry={entry} />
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
  const { pet, state, reacting, unreadCount, celebrating } = useBotPresence(entry, { hovered });
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  const sessions = useBotSessionStates(entry);
  const threadsKey = `sidebar-bot-threads:${entry.environmentId}:${entry.bot.id}`;
  const threadsShown = useUiStateStore((ui) => ui.projectExpandedById[threadsKey] ?? false);
  const setProjectExpanded = useUiStateStore((ui) => ui.setProjectExpanded);
  const running = sessions.filter((session) => session.status === "working").length;
  const needsYou = sessions.some((session) => session.status === "needs-input");
  return (
    <li>
      <div className="flex items-center gap-0.5">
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
            "flex h-8 min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md px-2 text-left text-13 text-sidebar-foreground outline-none select-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
            active
              ? "bg-sidebar-row-active ring-1 ring-inset ring-sidebar-border/70 dark:ring-input/70"
              : "transition-colors duration-100 ease-out hover:bg-sidebar-row-hover hover:duration-0",
          )}
        >
          <BotPetAvatar
            pet={pet}
            state={state}
            size={24}
            animate={hovered || reacting}
            confetti={celebrating}
          />
          <span className="min-w-0 flex-1 truncate">
            <Var>{entry.bot.name}</Var>
          </span>
          <BotPetJobMark environmentId={entry.environmentId} petId={entry.bot.pet} />
          {needsYou ? (
            <span className="shrink-0 text-2xs text-warning-foreground">
              <T context="status of a bot that waits for the user's answer">needs you</T>
            </span>
          ) : running > 0 ? (
            <span className="shrink-0 text-2xs tabular-nums text-sidebar-muted-foreground">
              {gt`${{ count: running }} running`}
            </span>
          ) : null}
          <UnreadBadge count={unreadCount} />
        </button>
        {sessions.length === 0 ? null : (
          <Button
            size="icon-xs"
            variant="ghost-muted"
            aria-expanded={threadsShown}
            aria-label={
              threadsShown
                ? gt`Hide ${{ name: entry.bot.name }}'s threads`
                : gt`Show ${{ name: entry.bot.name }}'s threads`
            }
            onClick={() => setProjectExpanded(threadsKey, !threadsShown)}
          >
            <ChevronRightIcon
              className={cn("size-3.5 transition-transform", threadsShown && "rotate-90")}
            />
          </Button>
        )}
      </div>
      {threadsShown && sessions.length > 0 ? (
        <BotThreadList entry={entry} states={sessions} />
      ) : null}
    </li>
  );
}

const SIDEBAR_THREADS_SHOWN = 8;

/** The threads a bot started or watches, newest first, each with what it does now. */
function BotThreadList({
  entry,
  states,
}: {
  readonly entry: EnvironmentBot;
  readonly states: ReadonlyArray<BotSessionState>;
}) {
  const hidden = states.length - SIDEBAR_THREADS_SHOWN;
  return (
    <ul className="ms-6 flex flex-col gap-px border-s border-sidebar-border ps-1.5 pb-1">
      {states.slice(0, SIDEBAR_THREADS_SHOWN).map((state) => (
        <BotThreadRow key={`${state.ref.environmentId}:${state.ref.threadId}`} state={state} />
      ))}
      {hidden > 0 ? (
        <li>
          <button
            type="button"
            className="flex h-7 w-full items-center rounded-md px-2 text-left text-muted-foreground text-xs hover:bg-sidebar-row-hover hover:text-foreground"
            onClick={() =>
              useRightPanelStore
                .getState()
                .openBotSection(
                  { environmentId: entry.environmentId, threadId: entry.bot.threadId },
                  "sessions",
                )
            }
          >
            <T>
              <Var>{hidden}</Var> more
            </T>
          </button>
        </li>
      ) : null}
    </ul>
  );
}

function BotThreadRow({ state }: { readonly state: BotSessionState }) {
  const params = useParams({ strict: false });
  const { isMobile, setOpenMobile } = useSidebarMobile();
  const phrase = useBotSessionPhrase(state);
  const active =
    params.environmentId === state.ref.environmentId && params.threadId === state.ref.threadId;
  return (
    <li>
      <Link
        to="/$environmentId/$threadId"
        params={buildThreadRouteParams(state.ref)}
        onClick={() => {
          if (isMobile) setOpenMobile(false);
        }}
        aria-current={active ? "page" : undefined}
        title={`${state.title} · ${phrase}`}
        className={cn(
          "flex h-7 w-full items-center gap-2 rounded-md px-2 text-sidebar-foreground text-xs outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
          active ? "bg-sidebar-row-active" : "hover:bg-sidebar-row-hover",
        )}
      >
        <BotSessionStatusIcon state={state} />
        <span className="min-w-0 flex-1 truncate">{state.title}</span>
        {state.status === "working" || state.status === "needs-input" ? (
          <span className="shrink-0 text-muted-foreground">{phrase}</span>
        ) : null}
      </Link>
    </li>
  );
}

/** One pet in the collapsed row: no tile behind it, a dot under the open bot. */
function BotStripPet({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount, celebrating } = useBotPresence(entry, { hovered });
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  return (
    <li className="relative flex">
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
          <BotPetAvatar
            pet={pet}
            state={state}
            size={32}
            animate={hovered || reacting}
            confetti={celebrating}
          />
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
