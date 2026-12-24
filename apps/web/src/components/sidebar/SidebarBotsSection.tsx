import type { BotSessionState } from "@t3tools/client-runtime/state/bot-status";
import { useAtomValue } from "@effect/atom-react";
import { holdBotOrder } from "@t3tools/client-runtime/bot-status";
import { botsNeedingMachineLabel } from "@t3tools/client-runtime/bots";
import { botMessagePreview } from "@t3tools/shared/botNotifications";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { T, useGT, Var } from "gt-react";
import { ChevronRightIcon, PlusIcon } from "~/lib/icons";
import { useState } from "react";

import { cn } from "~/lib/utils";
import type { EnvironmentBot } from "../../state/botEntries";
import {
  botEntryKey,
  botsListedAtom,
  botStatuses,
  openBotDialog,
  useBotSessionStates,
  useBotStatus,
  useEnvironmentBots,
} from "../../state/bots";
import { useEnvironmentLabel } from "../../state/environments";
import { useRightPanelStore } from "../../rightPanelStore";
import { textDirection } from "../../textDirection";
import { buildThreadRouteParams } from "../../threadRoutes";
import { useUiStateStore } from "../../uiStateStore";
import { useBotEnvironments } from "../bots/BotDialogs";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { BotSessionStatusIcon, useBotSessionPhrase } from "../bots/BotSessionPill";
import { useBotStatusLabel } from "../bots/botStatusCopy";
import { BUILT_IN_PET_IDS, useBotPet } from "../bots/petRegistry";
import { BotPetJobMark } from "../bots/pets/PetJobStatus";
import { useBotPresence } from "../bots/useBotPresence";
import { useStartBotMaker } from "../bots/useStartBotMaker";
import { Button } from "../ui/button";
import { CollapsibleSectionHeader } from "../ui/collapsible-section-header";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { useSidebarMobile } from "../ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";
import { RelativeTimeLabel } from "./SidebarThreadRow";

// Stored with the project folders' expansion, under a key no project id can take.
const BOTS_SECTION_KEY = "sidebar-section:bots";
const PREVIEW_MAX_LENGTH = 120;

export function SidebarBotsSection() {
  const gt = useGT();
  const bots = useEnvironmentBots();
  const environments = useBotEnvironments();
  const expanded = useUiStateStore((state) => state.projectExpandedById[BOTS_SECTION_KEY] ?? true);
  const setProjectExpanded = useUiStateStore((state) => state.setProjectExpanded);
  const startMaker = useStartBotMaker();
  const listed = useAtomValue(botsListedAtom);
  const liveOrder = useAtomValue(botStatuses.orderedKeysAtom);
  // The order the user is looking at: rows do not move under the pointer or the focus.
  const [held, setHeld] = useState<ReadonlyArray<string> | null>(null);
  if (environments.length === 0 && bots.length === 0) return null;
  const makerEnvironment = environments[0];
  const byKey = new Map(bots.map((entry) => [botEntryKey(entry), entry]));
  const ordered = holdBotOrder(held, liveOrder).flatMap((key) => byKey.get(key) ?? []);
  const machineKeys = botsNeedingMachineLabel(bots, botEntryKey);
  return (
    <section
      aria-label={gt`Bots`}
      className="mb-1"
      onPointerEnter={() => setHeld(liveOrder)}
      onPointerLeave={() => setHeld(null)}
      onFocus={() => setHeld((current) => current ?? liveOrder)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setHeld(null);
      }}
    >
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
      {bots.length === 0 ? (
        expanded && listed ? (
          <FirstBotRow />
        ) : null
      ) : expanded ? (
        <ul className="flex flex-col gap-px">
          {ordered.map((entry) => (
            <BotRow
              key={botEntryKey(entry)}
              entry={entry}
              showMachine={machineKeys.has(botEntryKey(entry))}
            />
          ))}
        </ul>
      ) : (
        <ul className="flex flex-wrap gap-x-2 gap-y-2.5 px-2 py-2">
          {ordered.map((entry) => (
            <BotStripPet
              key={botEntryKey(entry)}
              entry={entry}
              showMachine={machineKeys.has(botEntryKey(entry))}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function FirstBotRow() {
  const pet = useBotPet(null, BUILT_IN_PET_IDS[0]!);
  return (
    <button
      type="button"
      onClick={() => openBotDialog({ kind: "create" })}
      className="flex h-8 w-full cursor-pointer items-center gap-2 rounded-md px-2 text-left text-13 text-sidebar-foreground outline-none select-none hover:bg-sidebar-row-hover focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
    >
      <BotPetAvatar pet={pet} state="idle" size={24} />
      <span className="min-w-0 truncate">
        <T>Make your first bot</T>
      </span>
    </button>
  );
}

/** What a screen reader says for a bot: its name, its machine, how it is and what is new. */
function useSpokenBot(
  entry: EnvironmentBot,
  label: string | null,
  machine: string | null,
  unreadCount: number,
): string {
  const gt = useGT();
  return [
    entry.bot.name,
    machine,
    label,
    unreadCount > 0 ? gt`${{ count: unreadCount }} new` : null,
  ]
    .filter((part) => part !== null)
    .join(", ");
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

/** In place of the count while the bot waits on the user. */
function NeedsYouBadge({ className }: { readonly className?: string }) {
  return (
    <span
      className={cn(
        "inline-flex size-4 items-center justify-center rounded-full bg-warning text-2xs font-semibold leading-none text-black",
        className,
      )}
    >
      !
    </span>
  );
}

interface BotEntryProps {
  readonly entry: EnvironmentBot;
  /** Another machine has a bot of the same name. */
  readonly showMachine: boolean;
}

function BotRow({ entry, showMachine }: BotEntryProps) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount, celebrating } = useBotPresence(entry, { hovered });
  const status = useBotStatus(entry);
  const offline = status.kind === "offline";
  const machine = useEnvironmentLabel(showMachine ? entry.environmentId : null);
  const open = useOpenBot(entry);
  const active = useIsOpen(entry);
  const sessions = useBotSessionStates(entry);
  const threadsKey = `sidebar-bot-threads:${entry.environmentId}:${entry.bot.id}`;
  const threadsShown = useUiStateStore((ui) => ui.projectExpandedById[threadsKey] ?? false);
  const setProjectExpanded = useUiStateStore((ui) => ui.setProjectExpanded);
  const running = sessions.filter((session) => session.status === "working").length;
  const statusLabel = useBotStatusLabel(entry, status);
  const label = statusLabel ?? (running > 0 ? gt`${{ count: running }} running` : null);
  const spoken = useSpokenBot(entry, label, machine, unreadCount);
  const { lastReply } = entry.bot;
  const waiting = sessions.find((session) => session.status === "needs-input");
  const about =
    waiting !== undefined
      ? waiting.title
      : lastReply === undefined
        ? null
        : botMessagePreview(lastReply.text, PREVIEW_MAX_LENGTH);
  return (
    <li>
      <div className="flex items-center gap-0.5">
        <button
          type="button"
          onClick={open}
          onPointerEnter={() => setHovered(true)}
          onPointerLeave={() => setHovered(false)}
          aria-current={active ? "page" : undefined}
          aria-label={spoken}
          // Matches the thread rows' hover, open and focus treatment.
          className={cn(
            "flex min-h-8 min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-left text-13 text-sidebar-foreground outline-none select-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
            active
              ? "bg-sidebar-row-active ring-1 ring-inset ring-sidebar-border/70 dark:ring-input/70"
              : "transition-colors duration-100 ease-out hover:bg-sidebar-row-hover hover:duration-0",
          )}
        >
          <BotPetAvatar
            pet={pet}
            state={state}
            size={24}
            animate={!offline && (hovered || reacting)}
            hold={offline}
            confetti={celebrating}
            className={cn(offline && "opacity-50")}
          />
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="flex min-w-0 items-baseline gap-1.5">
              <span className="min-w-0 truncate" dir={textDirection(entry.bot.name)}>
                {entry.bot.name}
              </span>
              {machine === null ? null : (
                <span className="min-w-0 shrink-2 truncate text-2xs text-sidebar-muted-foreground">
                  {machine}
                </span>
              )}
              {lastReply === undefined ? null : (
                <span className="ms-auto shrink-0 text-2xs tabular-nums text-sidebar-muted-foreground">
                  <RelativeTimeLabel timestamp={lastReply.at} />
                </span>
              )}
            </span>
            {label === null && about === null ? null : (
              <span className="truncate text-2xs tabular-nums text-sidebar-muted-foreground">
                {label === null ? null : (
                  <span className={cn(status.kind === "needs-you" && "text-warning-foreground")}>
                    {label}
                  </span>
                )}
                {label === null || about === null ? null : " · "}
                {about === null ? null : <bdi>{about}</bdi>}
              </span>
            )}
          </span>
          <BotPetJobMark environmentId={entry.environmentId} petId={entry.bot.pet} />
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
function BotStripPet({ entry, showMachine }: BotEntryProps) {
  const [hovered, setHovered] = useState(false);
  const { pet, state, reacting, unreadCount, celebrating } = useBotPresence(entry, { hovered });
  const status = useBotStatus(entry);
  const offline = status.kind === "offline";
  const machine = useEnvironmentLabel(showMachine ? entry.environmentId : null);
  const statusLabel = useBotStatusLabel(entry, status);
  const spoken = useSpokenBot(entry, statusLabel, machine, unreadCount);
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
              aria-label={spoken}
              className="relative flex cursor-pointer rounded-full outline-none transition-transform duration-150 ease-out hover:-translate-y-0.5 hover:scale-110 focus-visible:-translate-y-0.5 focus-visible:scale-110 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring motion-reduce:transition-none"
            />
          }
        >
          <BotPetAvatar
            pet={pet}
            state={state}
            size={32}
            animate={!offline && (hovered || reacting)}
            hold={offline}
            confetti={celebrating}
            className={cn(offline && "opacity-50")}
          />
          {status.kind === "needs-you" ? (
            <NeedsYouBadge className="absolute -top-1 -right-1.5" />
          ) : (
            <UnreadBadge count={unreadCount} className="absolute -top-1 -right-1.5" />
          )}
        </TooltipTrigger>
        <TooltipPopup side="top">
          {[entry.bot.name, machine, statusLabel].filter((part) => part !== null).join(" · ")}
        </TooltipPopup>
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
