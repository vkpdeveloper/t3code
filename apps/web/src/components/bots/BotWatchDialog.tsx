import { useAtomValue } from "@effect/atom-react";
import { BOT_WATCH_GOAL_MAX_LENGTH, type Bot } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { T, useGT, useMessages } from "gt-react";
import { useId, useState } from "react";

import type { EnvironmentBot } from "../../state/botEntries";
import { botSessionFor, openBotDialog, useEnvironmentBots } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import {
  Dialog,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { Label } from "../ui/label";
import { Radio, RadioGroup } from "../ui/radio-group";
import { Textarea } from "../ui/textarea";
import { toastBotFailure } from "./botFailureToast";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

/**
 * Hands a thread to a bot, with an optional goal it follows the thread up toward. A bot on
 * another machine watches it over that machine's link. With `botId`, edits that watch's goal.
 */
export function BotWatchDialog({
  threadRef,
  botId,
  onClose,
}: {
  readonly threadRef: ScopedThreadRef;
  readonly botId: Bot["id"] | undefined;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const id = useId();
  const local = useEnvironmentBots().filter((entry) => entry.bot.threadId !== threadRef.threadId);
  const editing = botId === undefined ? undefined : local.find((entry) => entry.bot.id === botId);
  const [picked, setPicked] = useState<Bot["id"] | null>(null);
  const chosen =
    editing ??
    local.find((entry) => entry.bot.id === picked) ??
    local.find((entry) => botSessionFor(entry, threadRef.threadId)?.watching !== true) ??
    local[0];
  const [goal, setGoal] = useState(
    () => (editing && botSessionFor(editing, threadRef.threadId)?.goal) ?? "",
  );
  const [saving, setSaving] = useState(false);
  const watch = useAtomCommand(serverEnvironment.watchBotThread);
  const canWatch = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(
      chosen?.environmentId ?? threadRef.environmentId,
    ),
  );

  const canCreate = useAtomValue(
    serverEnvironment.createBot.permissionAtom(threadRef.environmentId),
  );

  const submit = async () => {
    if (chosen === undefined) return;
    setSaving(true);
    const trimmed = goal.trim();
    const result = await watch({
      environmentId: chosen.environmentId,
      input: {
        botId: chosen.bot.id,
        threadId: threadRef.threadId,
        ...(chosen.environmentId === threadRef.environmentId
          ? {}
          : { environmentId: threadRef.environmentId }),
        watching: true,
        goal: trimmed === "" ? null : trimmed,
      },
    });
    setSaving(false);
    if (result._tag === "Success") {
      onClose();
      return;
    }
    toastBotFailure(
      editing === undefined ? gt`Could not start watching` : gt`Could not save the goal`,
      result,
      m,
    );
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            {editing === undefined ? <T>Watch with a bot</T> : <T>Edit goal</T>}
          </DialogTitle>
        </DialogHeader>
        <DialogPanel>
          {chosen === undefined ? (
            <div className="space-y-3">
              <p className="text-sm text-muted-foreground">
                <T>No bots yet.</T>
              </p>
              {canCreate ? (
                <Button size="sm" onClick={() => openBotDialog({ kind: "create" })}>
                  <T>Make a bot</T>
                </Button>
              ) : null}
            </div>
          ) : (
            <div className="space-y-4">
              {editing === undefined ? (
                <RadioGroup
                  aria-label={gt`Bot`}
                  value={chosen.bot.id}
                  onValueChange={(value) => setPicked(value as Bot["id"])}
                >
                  {local.map((entry) => (
                    <BotOption key={entry.bot.id} entry={entry} />
                  ))}
                </RadioGroup>
              ) : null}
              <div className="space-y-1.5">
                <Label htmlFor={`${id}-goal`}>
                  <T>Goal</T>
                </Label>
                <Textarea
                  id={`${id}-goal`}
                  value={goal}
                  maxLength={BOT_WATCH_GOAL_MAX_LENGTH}
                  placeholder={gt`Until when? (optional)`}
                  onChange={(event) => setGoal(event.target.value)}
                />
              </div>
            </div>
          )}
        </DialogPanel>
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            <T>Cancel</T>
          </Button>
          <Button
            size="sm"
            disabled={chosen === undefined || saving || !canWatch}
            onClick={() => void submit()}
          >
            {editing === undefined ? (
              <T context="verb, hands the thread to a bot">Watch</T>
            ) : (
              <T context="verb, saves a goal">Save</T>
            )}
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}

function BotOption({ entry }: { readonly entry: EnvironmentBot }) {
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  return (
    <label className="flex cursor-pointer items-center gap-3 rounded-lg border px-3 py-2 text-sm">
      <Radio value={entry.bot.id} />
      <BotPetAvatar pet={pet} state="idle" size={24} />
      <span className="min-w-0 flex-1 truncate font-medium">{entry.bot.name}</span>
      {entry.bot.paused ? (
        <span className="shrink-0 text-xs text-muted-foreground">
          <T context="status of a bot">Paused</T>
        </span>
      ) : null}
    </label>
  );
}
