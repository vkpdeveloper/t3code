import { useAtomValue } from "@effect/atom-react";
import { withBotStep } from "@t3tools/client-runtime/bot-status";
import { botLiveActivity, botPetCareMotion } from "@t3tools/client-runtime/bots";
import type { BotPetCare } from "@t3tools/contracts/botPets";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { botStep } from "@t3tools/shared/botChatActivity";
import { useGT, useMessages } from "gt-react";
import {
  BellIcon,
  BellOffIcon,
  BoneIcon,
  EllipsisIcon,
  MonitorIcon,
  EraserIcon,
  HandHeartIcon,
  ListTreeIcon,
  MessagesSquareIcon,
  PanelRightIcon,
  PauseIcon,
  PlayIcon,
  SettingsIcon,
  SquareIcon,
  PawPrintIcon,
  TextSearchIcon,
  UserPlusIcon,
} from "~/lib/icons";
import { useState } from "react";

import { requestConfirmDialog } from "../../confirmDialog";
import type { EnvironmentBot } from "../../state/botEntries";
import { openBotDialog, useBotStatus } from "../../state/bots";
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
import { PopoverTrigger } from "../ui/popover";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { toastBotFailure, toastBotUndo } from "./botFailureToast";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotPetJobLine } from "./pets/PetJobStatus";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";
import { useBotStatusLabel } from "./botStatusCopy";
import { useBotPresence, useOpenGreeting } from "./useBotPresence";
import { useStopTurn } from "./useStopTurn";
import { putBotOnDesktop } from "./desktopPets/putBotOnDesktop";
import { useBotShowWork } from "./botShowWork";

const CARE_MS = 2_400;

/**
 * A bot thread's header, in place of the normal thread header: its pet and name, which open its
 * details, then its status and controls.
 */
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
  const presenceRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const items = useQuietThreadVisibleTurnItems(presenceRef);
  const activeRunId = useQuietThreadShell(presenceRef)?.runtime?.activeRunId ?? null;
  const live = botLiveActivity(items, activeRunId);
  const opening = useOpenGreeting(entry);
  const { ref, pet, state, reacting, celebrating } = useBotPresence(entry, {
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
  const statusLabel = useBotStatusLabel(
    entry,
    withBotStep(useBotStatus(entry), botStep(items, activeRunId)),
  );
  const { stop, disabled: stopDisabled } = useStopTurn(entry.environmentId);
  const pauseBot = useAtomCommand(serverEnvironment.setBotPaused);
  const canPause = useAtomValue(serverEnvironment.setBotPaused.permissionAtom(entry.environmentId));
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const canMute = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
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
  const undoLabel = gt({ context: "brings back what was deleted" })`Undo`;
  const setPaused = async (paused: boolean) => {
    const result = await pauseBot({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, paused },
    });
    toastBotFailure(paused ? gt`Could not pause the bot` : gt`Could not resume the bot`, result, m);
    if (paused && result._tag === "Success") {
      toastBotUndo(
        gt`Paused. It won't start anything until you resume.`,
        undoLabel,
        () => void setPaused(false),
      );
    }
  };
  const setMuted = async (muted: boolean) => {
    const result = await updateBot({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, muted },
    });
    toastBotFailure(muted ? gt`Could not mute the bot` : gt`Could not unmute the bot`, result, m);
    if (muted && result._tag === "Success") {
      toastBotUndo(gt`Muted. It can still ask for your OK.`, undoLabel, () => void setMuted(false));
    }
  };
  const pauseLabel = entry.bot.paused ? gt`Resume bot` : gt`Pause bot`;
  const muteLabel = entry.bot.muted
    ? gt({ context: "turns a bot's notifications back on" })`Unmute`
    : gt({ context: "turns a bot's notifications off" })`Mute`;
  // Its state in words, since each button shows what it does next.
  const stateLabel = [
    statusLabel,
    entry.bot.muted ? gt({ context: "a bot's notifications are off" })`Muted` : null,
  ]
    .filter((part) => part !== null)
    .join(" · ");
  const stopLabel = gt`Stop ${{ name: entry.bot.name }}`;
  const { rightPanelAvailable, rightPanelShortcutLabel } = panelControls;
  const detailsInPopover = panelControls.threadPanelPresentation === "popover";
  const nameButton = (
    <button
      type="button"
      className="flex min-w-0 cursor-pointer items-center gap-2 rounded-md outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      {...(detailsInPopover
        ? {}
        : {
            "aria-expanded": panelControls.threadPanelOpen,
            onClick: panelControls.onToggleThreadPanel,
          })}
    >
      <BotPetAvatar
        key={cared?.key ?? 0}
        pet={pet}
        state={cared?.state ?? state}
        size={28}
        animate={hovered || opening || reacting || cared !== null}
        confetti={celebrating && cared === null}
      />
      <span className="min-w-0 truncate" dir={textDirection(entry.bot.name)}>
        {entry.bot.name}
      </span>
    </button>
  );
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <div className="flex min-w-0 items-center gap-2">
        <h2 className="flex min-w-0 text-sm font-medium">
          {detailsInPopover ? (
            <PopoverTrigger handle={panelControls.threadPanelPopoverHandle} render={nameButton} />
          ) : (
            nameButton
          )}
        </h2>
        {stateLabel === "" ? null : (
          <span className="min-w-0 shrink-2 truncate text-xs tabular-nums text-muted-foreground">
            {stateLabel}
          </span>
        )}
        {activeRunId === null ? null : (
          <SharedTooltipTrigger
            render={
              <Button
                size="icon-xs"
                variant="ghost-muted"
                aria-label={stopLabel}
                disabled={stopDisabled}
                onClick={() => void stop({ threadId: entry.bot.threadId })}
              />
            }
            label={stopLabel}
            side="bottom"
          >
            <SquareIcon className="size-3 fill-current" />
          </SharedTooltipTrigger>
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
        {showWork ? (
          <Button size="xs" variant="outline" onClick={() => setShowWork(false)}>
            {gt`Show chat`}
          </Button>
        ) : null}
        <SharedTooltipTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost-muted"
              disabled={!canMute}
              aria-label={muteLabel}
              onClick={() => void setMuted(!entry.bot.muted)}
            />
          }
          label={muteLabel}
          side="bottom"
        >
          {entry.bot.muted ? <BellIcon /> : <BellOffIcon />}
        </SharedTooltipTrigger>
        <SharedTooltipTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost-muted"
              disabled={!canPause}
              aria-label={pauseLabel}
              onClick={() => void setPaused(!entry.bot.paused)}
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
            <MenuItem onClick={() => care("feed")}>
              <BoneIcon />
              {gt({ context: "give a bot's pet a treat" })`Feed`}
            </MenuItem>
            <MenuItem onClick={() => care("pet")}>
              <HandHeartIcon />
              {gt({ context: "stroke a bot's pet" })`Pet`}
            </MenuItem>
            <MenuItem disabled={!canTeach} onClick={() => setTeaching(true)}>
              <PawPrintIcon />
              {gt`Teach a motion`}
            </MenuItem>
            <MenuSeparator />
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
            <MenuItem disabled={!rightPanelAvailable} onClick={panelControls.onToggleRightPanel}>
              <PanelRightIcon />
              {panelControls.rightPanelOpen ? gt`Hide side panel` : gt`Show side panel`}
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
