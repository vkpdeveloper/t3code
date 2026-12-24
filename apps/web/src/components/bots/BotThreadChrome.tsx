import { useAtomValue } from "@effect/atom-react";
import {
  botLiveActivity,
  type BotLiveActivity,
  botPetCareMotion,
} from "@t3tools/client-runtime/bots";
import type { BotPetBaseState, BotPetCare } from "@t3tools/contracts/botPets";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { useGT, useMessages } from "gt-react";
import {
  BoneIcon,
  EllipsisIcon,
  MonitorIcon,
  EraserIcon,
  HandHeartIcon,
  ListTreeIcon,
  MessagesSquareIcon,
  PanelBottomIcon,
  PanelRightIcon,
  PauseIcon,
  PlayIcon,
  SettingsIcon,
  PawPrintIcon,
  TextSearchIcon,
  UserPlusIcon,
} from "~/lib/icons";
import { useState } from "react";

import { requestConfirmDialog } from "../../confirmDialog";
import type { EnvironmentBot } from "../../state/botEntries";
import { openBotDialog } from "../../state/bots";
import { botPetEnvironment } from "../../state/botPets";
import { useQuietThreadShell, useQuietThreadVisibleTurnItems } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { textDirection } from "../../textDirection";
import { GuestShareIndicator } from "../chat/GuestShareControls";
import { canShareWithGuestAtom } from "../chat/guestShareAvailability";
import { openGuestShareDialog } from "../chat/guestShareDialogState";
import { PanelLayoutControls, type PanelLayoutControlsProps } from "../chat/PanelLayoutControls";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuShortcut, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure } from "./botFailureToast";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotPetJobLine } from "./pets/PetJobStatus";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";
import { useBotPresence, useOpenGreeting } from "./useBotPresence";
import { putBotOnDesktop } from "./desktopPets/putBotOnDesktop";
import { useBotShowWork } from "./botShowWork";

function useLiveActivity(entry: EnvironmentBot): BotLiveActivity | null {
  const presenceRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const shell = useQuietThreadShell(presenceRef);
  const items = useQuietThreadVisibleTurnItems(presenceRef);
  return botLiveActivity(items, shell?.runtime?.activeRunId ?? null);
}

const WORKING_STATES = new Set<BotPetBaseState>(["thinking", "working", "talking", "searching"]);
const CARE_MS = 2_400;

/** A bot thread's header, in place of the normal thread header: its pet, name, status and controls. */
export function BotThreadHeader({
  entry,
  panelControls,
  onFindInThread,
}: {
  readonly entry: EnvironmentBot;
  readonly panelControls: PanelLayoutControlsProps;
  readonly onFindInThread?: ((threadRef: ScopedThreadRef) => void) | undefined;
}) {
  const gt = useGT();
  const [hovered, setHovered] = useState(false);
  const live = useLiveActivity(entry);
  const opening = useOpenGreeting(entry);
  const { ref, pet, status, state, reacting, celebrating } = useBotPresence(entry, {
    hovered: hovered || opening,
    live,
  });
  // Feed or Pet plays one motion here only; nothing is saved.
  const [cared, setCared] = useState<{ readonly state: string; readonly key: number } | null>(null);
  const care = (kind: BotPetCare) => {
    const key = (cared?.key ?? 0) + 1;
    setCared({ state: botPetCareMotion(kind, pet), key });
    window.setTimeout(
      () => setCared((current) => (current?.key === key ? null : current)),
      CARE_MS,
    );
  };
  const [teaching, setTeaching] = useState(false);
  const [showWork, setShowWork] = useBotShowWork({
    environmentId: entry.environmentId,
    threadId: entry.bot.threadId,
  });
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(entry.environmentId));
  const canShareWithGuest = useAtomValue(canShareWithGuestAtom(entry.environmentId));
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused);
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  const m = useMessages();
  const clearChat = useAtomCommand(serverEnvironment.clearBotChat);
  const canClearChat = useAtomValue(
    serverEnvironment.clearBotChat.permissionAtom(entry.environmentId),
  );
  const onClearChat = async () => {
    const message = gt`Clear ${{ name: entry.bot.name }}'s chat? The whole conversation is deleted and it starts fresh. Its settings, routines, files and memory stay.`;
    const confirmed = await requestConfirmDialog(message, {
      variant: "destructive",
      confirmLabel: gt`Clear chat`,
    });
    if (confirmed !== true) return;
    const result = await clearChat({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    });
    toastBotFailure(gt`Could not clear the chat`, result, m);
  };
  const statusLabel =
    status === "needs-you"
      ? gt({ context: "a bot's status" })`Needs you`
      : WORKING_STATES.has(status)
        ? gt({ context: "a bot's status" })`Working`
        : entry.bot.paused
          ? gt({ context: "a bot's status" })`Paused`
          : null;
  const pauseLabel = entry.bot.paused ? gt`Resume bot` : gt`Pause bot`;
  const { terminalAvailable, terminalShortcutLabel, rightPanelAvailable, rightPanelShortcutLabel } =
    panelControls;
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <Menu>
        <MenuTrigger
          render={<button type="button" className="flex shrink-0 cursor-pointer" />}
          aria-label={entry.bot.name}
          onPointerEnter={() => setHovered(true)}
          onPointerLeave={() => setHovered(false)}
        >
          <BotPetAvatar
            key={cared?.key ?? 0}
            pet={pet}
            state={cared?.state ?? state}
            size={28}
            animate={hovered || opening || reacting || cared !== null}
            confetti={celebrating && cared === null}
          />
        </MenuTrigger>
        <MenuPopup align="start">
          <MenuItem onClick={() => care("feed")}>
            <BoneIcon />
            {gt({ context: "give a bot's pet a treat" })`Feed`}
          </MenuItem>
          <MenuItem onClick={() => care("pet")}>
            <HandHeartIcon />
            {gt({ context: "stroke a bot's pet" })`Pet`}
          </MenuItem>
        </MenuPopup>
      </Menu>
      <div className="flex min-w-0 items-baseline gap-2">
        <h2 className="min-w-0 truncate text-sm font-medium" dir={textDirection(entry.bot.name)}>
          {entry.bot.name}
        </h2>
        {statusLabel === null ? null : (
          <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">
            {statusLabel}
          </span>
        )}
        <BotPetJobLine
          environmentId={entry.environmentId}
          petId={entry.bot.pet}
          onOpenDetails={() => {
            if (!panelControls.threadPanelOpen) panelControls.onToggleThreadPanel();
          }}
        />
      </div>
      <div className="ms-auto flex shrink-0 items-center gap-0.5">
        <GuestShareIndicator threadRef={ref} />
        <SharedTooltipTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost-muted"
              disabled={!canOperate}
              aria-label={pauseLabel}
              onClick={() =>
                void setPaused({
                  environmentId: entry.environmentId,
                  input: { botId: entry.bot.id, paused: !entry.bot.paused },
                })
              }
            />
          }
          label={pauseLabel}
          side="bottom"
        >
          {entry.bot.paused ? <PlayIcon /> : <PauseIcon />}
        </SharedTooltipTrigger>
        <PanelLayoutControls
          {...panelControls}
          showTerminalControl={false}
          showRightPanelControl={false}
        />
        <Menu>
          <SharedTooltipTrigger
            render={
              <MenuTrigger
                render={<Button size="icon-sm" variant="ghost-muted" aria-label={gt`More`} />}
              />
            }
            label={gt`More`}
            side="bottom"
          >
            <EllipsisIcon />
          </SharedTooltipTrigger>
          <MenuPopup align="end">
            <MenuItem disabled={!canTeach} onClick={() => setTeaching(true)}>
              <PawPrintIcon />
              {gt`Teach a motion`}
            </MenuItem>
            <MenuItem
              onClick={() =>
                openBotDialog({
                  kind: "settings",
                  environmentId: entry.environmentId,
                  botId: entry.bot.id,
                })
              }
            >
              <SettingsIcon />
              {gt`Bot settings`}
            </MenuItem>
            <MenuItem onClick={() => setShowWork(!showWork)}>
              {showWork ? <MessagesSquareIcon /> : <ListTreeIcon />}
              {showWork ? gt`Show chat` : gt`Show work`}
            </MenuItem>
            <MenuItem disabled={!canClearChat} onClick={() => void onClearChat()}>
              <EraserIcon />
              {gt`Clear chat`}
            </MenuItem>
            {window.desktopBridge?.setPetOverlay === undefined ? null : (
              <MenuItem onClick={() => void putBotOnDesktop(entry.environmentId, entry.bot.id)}>
                <MonitorIcon />
                {gt`Put on desktop`}
              </MenuItem>
            )}
            <MenuSeparator />
            <MenuItem disabled={!terminalAvailable} onClick={panelControls.onToggleTerminal}>
              <PanelBottomIcon />
              {gt`Toggle terminal drawer`}
              {terminalShortcutLabel ? <MenuShortcut>{terminalShortcutLabel}</MenuShortcut> : null}
            </MenuItem>
            <MenuItem disabled={!rightPanelAvailable} onClick={panelControls.onToggleRightPanel}>
              <PanelRightIcon />
              {gt`Toggle right panel`}
              {rightPanelShortcutLabel ? (
                <MenuShortcut>{rightPanelShortcutLabel}</MenuShortcut>
              ) : null}
            </MenuItem>
            {onFindInThread === undefined && !canShareWithGuest ? null : <MenuSeparator />}
            {onFindInThread === undefined ? null : (
              <MenuItem onClick={() => onFindInThread(ref)}>
                <TextSearchIcon />
                {gt`Find in thread`}
              </MenuItem>
            )}
            {canShareWithGuest ? (
              <MenuItem onClick={() => openGuestShareDialog(ref)}>
                <UserPlusIcon />
                {gt`Share with guest`}
              </MenuItem>
            ) : null}
          </MenuPopup>
        </Menu>
      </div>
      <TeachMotionDialog
        environmentId={entry.environmentId}
        petId={pet.id}
        open={teaching}
        onOpenChange={setTeaching}
      />
    </div>
  );
}
