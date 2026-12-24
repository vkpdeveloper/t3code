import { useAtomValue } from "@effect/atom-react";
import { botPetTileProgress } from "@t3tools/client-runtime/botPetJobs";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_DAILY_RUN_CAP_MAX,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotReasoningLevel,
  type BotVoice,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { useNavigate } from "@tanstack/react-router";
import { T, useGT, useMessages } from "gt-react";
import { PlusIcon, PawPrintIcon } from "~/lib/icons";
import { useId, useState } from "react";

import { buildThreadRouteParams } from "../../threadRoutes";
import { useEnvironments, usePrimaryEnvironmentId } from "../../state/environments";
import type { EnvironmentBot } from "../../state/botEntries";
import { botDialogAtom, openBotDialog, useEnvironmentBots } from "../../state/bots";
import { botPetEnvironment } from "../../state/botPets";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import {
  Dialog,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { Input } from "../ui/input";
import { Label } from "../ui/label";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../ui/select";
import { Textarea } from "../ui/textarea";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { BotMachinesNotReady } from "./BotMachinesNotReady";
import { BotModelPicker, useBotModelChoices } from "./BotModelField";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotVoiceField } from "./BotVoiceField";
import { BotWatchDialog } from "./BotWatchDialog";
import { BUILT_IN_PET_IDS, useBotPet, useBotPetList } from "./petRegistry";
import { AddPetDialog } from "./pets/AddPetDialog";
import { useAllPetJobs } from "./pets/usePetJobs";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";

export function BotDialogHost() {
  const dialog = useAtomValue(botDialogAtom);
  const bots = useEnvironmentBots();
  if (dialog === null) return null;
  if (dialog.kind === "create") return <BotCreateDialog onClose={() => openBotDialog(null)} />;
  if (dialog.kind === "watch") {
    return (
      <BotWatchDialog
        threadRef={dialog.threadRef}
        botId={dialog.botId}
        onClose={() => openBotDialog(null)}
      />
    );
  }
  const entry = bots.find(
    (candidate) =>
      candidate.environmentId === dialog.environmentId && candidate.bot.id === dialog.botId,
  );
  if (entry === undefined) return null;
  return (
    <BotSettingsDialog
      key={`${entry.environmentId}:${entry.bot.id}`}
      entry={entry}
      onClose={() => openBotDialog(null)}
    />
  );
}

/** Environments whose Labs → Bots is on and that are connected, primary first. */
export function useBotEnvironments() {
  const { environments } = useEnvironments();
  const primaryId = usePrimaryEnvironmentId();
  return environments
    .filter(
      (environment) =>
        environment.connection.phase === "connected" &&
        environment.serverConfig?.settings.botsEnabled === true,
    )
    .toSorted(
      (left, right) =>
        Number(right.environmentId === primaryId) - Number(left.environmentId === primaryId),
    );
}

function Field({
  label,
  htmlFor,
  children,
}: {
  readonly label: string;
  readonly htmlFor?: string;
  readonly children: React.ReactNode;
}) {
  return (
    <div className="space-y-1.5">
      {/* Block-level, so the label sits above inline controls such as the model picker too. */}
      <Label htmlFor={htmlFor} className="flex">
        {label}
      </Label>
      {children}
    </div>
  );
}

function PetPicker({
  environmentId,
  value,
  onChange,
}: {
  readonly environmentId: EnvironmentId;
  readonly value: string;
  readonly onChange: (pet: BotPetId) => void;
}) {
  const gt = useGT();
  const list = useBotPetList(environmentId);
  const [adding, setAdding] = useState(false);
  const canAdd = useAtomValue(botPetEnvironment.create.permissionAtom(environmentId));
  const machines = useBotEnvironments();
  const petIds = [...BUILT_IN_PET_IDS, ...(list?.custom.map((pet) => pet.id) ?? [])];
  return (
    <div className="space-y-2">
      <div role="radiogroup" aria-label={gt`Pet`} className="grid grid-cols-4 gap-2">
        {petIds.map((petId) => (
          <PetOption
            key={petId}
            environmentId={environmentId}
            petId={petId}
            selected={petId === value}
            onSelect={() => onChange(petId)}
          />
        ))}
      </div>
      <Button
        type="button"
        size="xs"
        variant="ghost-muted"
        disabled={!canAdd}
        onClick={() => setAdding(true)}
      >
        <PlusIcon />
        <T>Add your own pet</T>
      </Button>
      <AddPetDialog
        environmentId={environmentId}
        machines={machines}
        open={adding}
        onOpenChange={setAdding}
        onCreated={onChange}
      />
    </div>
  );
}

function PetOption({
  environmentId,
  petId,
  selected,
  onSelect,
}: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly selected: boolean;
  readonly onSelect: () => void;
}) {
  const m = useMessages();
  const [hovered, setHovered] = useState(false);
  const pet = useBotPet(environmentId, petId);
  const custom = useBotPetList(environmentId)?.custom.find((candidate) => candidate.id === petId);
  const jobs = useAllPetJobs(environmentId);
  const drawing = custom === undefined ? null : botPetTileProgress(custom, jobs, m);
  return (
    <button
      type="button"
      role="radio"
      aria-checked={selected}
      onClick={onSelect}
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      className={
        selected
          ? "flex min-w-0 flex-col items-center gap-1 rounded-lg border border-primary bg-primary/5 p-2 text-xs"
          : "flex min-w-0 cursor-pointer flex-col items-center gap-1 rounded-lg border border-border p-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
      }
    >
      <BotPetAvatar
        pet={pet}
        state={hovered || selected ? "greeting" : "idle"}
        size={40}
        animate={hovered}
      />
      <span className="max-w-full truncate">{m(pet.label)}</span>
      {drawing === null ? null : (
        <span className="max-w-full truncate text-2xs text-muted-foreground">{drawing}</span>
      )}
    </button>
  );
}

function BotCreateDialog({ onClose }: { readonly onClose: () => void }) {
  const gt = useGT();
  const id = useId();
  const navigate = useNavigate();
  const environments = useBotEnvironments();
  const [environmentId, setEnvironmentId] = useState<EnvironmentId | null>(null);
  const chosenEnvironment =
    environments.find((environment) => environment.environmentId === environmentId) ??
    environments[0];
  const [name, setName] = useState("");
  const [pet, setPet] = useState<BotPetId>(BUILT_IN_PET_IDS[0]!);
  const [model, setModel] = useState<ModelSelection | null>(null);
  const [instructions, setInstructions] = useState("");
  const [antiJobs, setAntiJobs] = useState("");
  const [voice, setVoice] = useState<BotVoice | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const m = useMessages();
  const createBot = useAtomCommand(serverEnvironment.createBot);
  const canCreate = useAtomValue(
    serverEnvironment.createBot.permissionAtom(
      chosenEnvironment?.environmentId ?? ("" as EnvironmentId),
    ),
  );

  const submit = async (selection: ModelSelection | null) => {
    if (chosenEnvironment === undefined || selection === null || name.trim() === "") return;
    setSaving(true);
    setError(null);
    const result = await createBot({
      environmentId: chosenEnvironment.environmentId,
      input: {
        name: name.trim(),
        pet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        modelSelection: selection,
        ...(voice === null ? {} : { voice }),
      },
    });
    setSaving(false);
    if (result._tag === "Failure") {
      setError(
        errorDisplayMessage(squashAtomCommandFailure(result), m) ?? gt`Could not create the bot.`,
      );
      return;
    }
    onClose();
    void navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams(
        scopeThreadRef(chosenEnvironment.environmentId, result.value.bot.threadId),
      ),
    });
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>New bot</T>
          </DialogTitle>
        </DialogHeader>
        {chosenEnvironment === undefined ? (
          <DialogPanel>
            <p className="text-muted-foreground text-sm">
              <T>Turn on Bots in Settings → Labs on a connected machine first.</T>
            </p>
          </DialogPanel>
        ) : (
          <BotCreateForm
            id={id}
            environments={environments}
            environmentId={chosenEnvironment.environmentId}
            onEnvironmentChange={(next) => {
              setEnvironmentId(next);
              setModel(null);
              // A custom pet lives on one machine.
              setPet(BUILT_IN_PET_IDS[0]!);
            }}
            name={name}
            onNameChange={setName}
            pet={pet}
            onPetChange={setPet}
            model={model}
            onModelChange={setModel}
            instructions={instructions}
            onInstructionsChange={setInstructions}
            antiJobs={antiJobs}
            onAntiJobsChange={setAntiJobs}
            voice={voice}
            onVoiceChange={setVoice}
            disabled={saving || !canCreate}
            error={error}
            onCancel={onClose}
            onSubmit={submit}
            submitLabel={gt`Create bot`}
          />
        )}
      </DialogPopup>
    </Dialog>
  );
}

function BotCreateForm(props: {
  readonly id: string;
  readonly environments: ReturnType<typeof useBotEnvironments>;
  readonly environmentId: EnvironmentId;
  readonly onEnvironmentChange: (environmentId: EnvironmentId) => void;
  readonly name: string;
  readonly onNameChange: (name: string) => void;
  readonly pet: BotPetId;
  readonly onPetChange: (pet: BotPetId) => void;
  readonly model: ModelSelection | null;
  readonly onModelChange: (model: ModelSelection) => void;
  readonly instructions: string;
  readonly onInstructionsChange: (value: string) => void;
  readonly antiJobs: string;
  readonly onAntiJobsChange: (value: string) => void;
  readonly voice: BotVoice | null;
  readonly onVoiceChange: (value: BotVoice | null) => void;
  readonly disabled: boolean;
  readonly error: string | null;
  readonly onCancel: () => void;
  readonly onSubmit: (model: ModelSelection | null) => void;
  readonly submitLabel: string;
}) {
  const gt = useGT();
  const { defaultSelection } = useBotModelChoices(props.environmentId);
  const { environments: allEnvironments } = useEnvironments();
  const hasUnready = allEnvironments.length > props.environments.length;
  const selection = props.model ?? defaultSelection;
  return (
    <>
      <DialogPanel>
        <div className="space-y-4">
          <Field label={gt`Name`} htmlFor={`${props.id}-name`}>
            <Input
              id={`${props.id}-name`}
              value={props.name}
              maxLength={BOT_NAME_MAX_LENGTH}
              onChange={(event) => props.onNameChange(event.target.value)}
            />
          </Field>
          <Field label={gt`Pet`}>
            <PetPicker
              environmentId={props.environmentId}
              value={props.pet}
              onChange={props.onPetChange}
            />
          </Field>
          {props.environments.length > 1 || hasUnready ? (
            <Field label={gt`Machine`}>
              <Select
                value={props.environmentId}
                items={Object.fromEntries(
                  props.environments.map((environment) => [
                    environment.environmentId,
                    environment.label,
                  ]),
                )}
                onValueChange={(value) => props.onEnvironmentChange(value as EnvironmentId)}
              >
                <SelectTrigger aria-label={gt`Machine`}>
                  <SelectValue />
                </SelectTrigger>
                <SelectPopup>
                  {props.environments.map((environment) => (
                    <SelectItem key={environment.environmentId} value={environment.environmentId}>
                      {environment.label}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
              <BotMachinesNotReady ready={props.environments} />
            </Field>
          ) : null}
          <Field label={gt`Model`}>
            <BotModelPicker
              environmentId={props.environmentId}
              value={props.model}
              onChange={props.onModelChange}
              disabled={props.disabled}
            />
          </Field>
          <Field label={gt`Instructions`} htmlFor={`${props.id}-instructions`}>
            <Textarea
              id={`${props.id}-instructions`}
              value={props.instructions}
              maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
              placeholder={gt`Its one job`}
              onChange={(event) => props.onInstructionsChange(event.target.value)}
            />
          </Field>
          <Field label={gt`How it talks`} htmlFor={`${props.id}-voice`}>
            <BotVoiceField
              id={`${props.id}-voice`}
              value={props.voice}
              onChange={props.onVoiceChange}
              disabled={props.disabled}
            />
          </Field>
          <Field label={gt`Things it must not do`} htmlFor={`${props.id}-anti-jobs`}>
            <Textarea
              id={`${props.id}-anti-jobs`}
              value={props.antiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              onChange={(event) => props.onAntiJobsChange(event.target.value)}
            />
          </Field>
          {props.error === null ? null : (
            <p role="alert" className="text-sm text-destructive">
              {props.error}
            </p>
          )}
        </div>
      </DialogPanel>
      <DialogFooter>
        <Button variant="outline" size="sm" onClick={props.onCancel}>
          <T>Cancel</T>
        </Button>
        <Button
          size="sm"
          disabled={props.disabled || props.name.trim() === "" || selection === null}
          onClick={() => props.onSubmit(selection)}
        >
          {props.submitLabel}
        </Button>
      </DialogFooter>
    </>
  );
}

/** The highest reasoning the bot may switch itself to; it starts at the model's default. */
function BotReasoningLimitField({
  value,
  onChange,
  disabled,
}: {
  readonly value: BotReasoningLevel;
  readonly onChange: (value: BotReasoningLevel) => void;
  readonly disabled: boolean;
}) {
  const gt = useGT();
  const labels: Record<BotReasoningLevel, string> = {
    low: gt({ context: "reasoning effort" })`Low`,
    medium: gt({ context: "reasoning effort" })`Medium`,
    high: gt({ context: "reasoning effort" })`High`,
    xhigh: gt({ context: "reasoning effort" })`Extra High`,
  };
  return (
    <ToggleGroup
      aria-label={gt`Reasoning limit`}
      className="flex-wrap"
      disabled={disabled}
      value={[value]}
      onValueChange={(next) => {
        const picked = BOT_REASONING_LEVELS.find((level) => level === next[0]);
        if (picked !== undefined) onChange(picked);
      }}
    >
      {BOT_REASONING_LEVELS.map((level) => (
        <Toggle key={level} value={level}>
          {labels[level]}
        </Toggle>
      ))}
    </ToggleGroup>
  );
}

function BotSettingsDialog({
  entry,
  onClose,
}: {
  readonly entry: EnvironmentBot;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const id = useId();
  const navigate = useNavigate();
  const { bot, environmentId } = entry;
  const [name, setName] = useState(bot.name);
  const [pet, setPet] = useState<BotPetId>(bot.pet);
  const [instructions, setInstructions] = useState(bot.instructions);
  const [antiJobs, setAntiJobs] = useState(bot.antiJobs);
  const [voice, setVoice] = useState<BotVoice | null>(bot.voice);
  const [reasoningLimit, setReasoningLimit] = useState<BotReasoningLevel>(bot.reasoningLimit);
  const [routineModel, setRoutineModel] = useState<ModelSelection | null>(
    bot.routineModelSelection,
  );
  const [dailyCap, setDailyCap] = useState(bot.dailyRunCap === null ? "" : String(bot.dailyRunCap));
  const [muted, setMuted] = useState(bot.muted);
  const [rememberWholeConversation, setRememberWholeConversation] = useState(
    bot.rememberWholeConversation,
  );
  const [watchAll, setWatchAll] = useState(bot.watchAll !== "off");
  const [briefTime, setBriefTime] = useState(bot.morningBrief?.time ?? null);
  const brief = briefTime === null ? null : localMorningBrief(briefTime);
  const briefValid = briefTime === null || brief !== null;
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const [teaching, setTeaching] = useState(false);
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const m = useMessages();
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const deleteBot = useAtomCommand(serverEnvironment.deleteBot);
  const canOperate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const parsedCap = dailyCap.trim() === "" ? null : Number.parseInt(dailyCap, 10);
  const capValid =
    parsedCap === null ||
    (Number.isInteger(parsedCap) && parsedCap >= 1 && parsedCap <= BOT_DAILY_RUN_CAP_MAX);

  const save = async () => {
    if (name.trim() === "" || !capValid || !briefValid) return;
    setSaving(true);
    setError(null);
    const result = await updateBot({
      environmentId,
      input: {
        botId: bot.id,
        // Sent only when changed, so saving elsewhere keeps the time zone it was set in.
        ...(briefTime === (bot.morningBrief?.time ?? null) ? {} : { morningBrief: brief }),
        name: name.trim(),
        pet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        voice,
        reasoningLimit,
        routineModelSelection: routineModel,
        dailyRunCap: parsedCap,
        muted,
        rememberWholeConversation,
        watchAll: watchAll ? "machine" : "off",
      },
    });
    setSaving(false);
    if (result._tag === "Success") {
      onClose();
      return;
    }
    setError(
      errorDisplayMessage(squashAtomCommandFailure(result), m) ?? gt`Could not save the bot.`,
    );
  };

  const remove = async () => {
    setSaving(true);
    const result = await deleteBot({ environmentId, input: { botId: bot.id, deleteFiles } });
    setSaving(false);
    if (result._tag === "Failure") {
      setError(
        errorDisplayMessage(squashAtomCommandFailure(result), m) ?? gt`Could not delete the bot.`,
      );
      return;
    }
    onClose();
    void navigate({ to: "/" });
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Bot settings</T>
          </DialogTitle>
        </DialogHeader>
        <DialogPanel>
          <div className="space-y-4">
            <Field label={gt`Name`} htmlFor={`${id}-name`}>
              <Input
                id={`${id}-name`}
                value={name}
                maxLength={BOT_NAME_MAX_LENGTH}
                onChange={(event) => setName(event.target.value)}
              />
            </Field>
            <Field label={gt`Pet`}>
              <PetPicker environmentId={environmentId} value={pet} onChange={setPet} />
              <Button
                type="button"
                size="xs"
                variant="ghost-muted"
                disabled={!canTeach}
                onClick={() => setTeaching(true)}
              >
                <PawPrintIcon />
                <T>Teach a motion</T>
              </Button>
              <TeachMotionDialog
                environmentId={environmentId}
                petId={pet}
                open={teaching}
                onOpenChange={setTeaching}
              />
            </Field>
            <Field label={gt`Instructions`} htmlFor={`${id}-instructions`}>
              <Textarea
                id={`${id}-instructions`}
                value={instructions}
                maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
                onChange={(event) => setInstructions(event.target.value)}
              />
            </Field>
            <Field label={gt`How it talks`} htmlFor={`${id}-voice`}>
              <BotVoiceField id={`${id}-voice`} value={voice} onChange={setVoice} />
            </Field>
            <Field label={gt`Things it must not do`} htmlFor={`${id}-anti-jobs`}>
              <Textarea
                id={`${id}-anti-jobs`}
                value={antiJobs}
                maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
                onChange={(event) => setAntiJobs(event.target.value)}
              />
            </Field>
            <Field label={gt`Reasoning limit`}>
              <BotReasoningLimitField
                value={reasoningLimit}
                onChange={setReasoningLimit}
                disabled={saving}
              />
            </Field>
            <Field label={gt`Model for routines`}>
              <div className="flex flex-wrap items-center gap-2">
                <BotModelPicker
                  environmentId={environmentId}
                  value={routineModel ?? bot.modelSelection}
                  onChange={setRoutineModel}
                  disabled={saving}
                />
                {routineModel !== null ? (
                  <Button variant="ghost-muted" size="sm" onClick={() => setRoutineModel(null)}>
                    <T>Use the thread's model</T>
                  </Button>
                ) : null}
              </div>
            </Field>
            <Field label={gt`Unattended runs per day`} htmlFor={`${id}-cap`}>
              <Input
                id={`${id}-cap`}
                inputMode="numeric"
                value={dailyCap}
                placeholder={gt`No limit`}
                aria-invalid={!capValid}
                onChange={(event) => setDailyCap(event.target.value)}
              />
            </Field>
            <label className="flex items-center gap-2 text-sm">
              <Checkbox checked={muted} onCheckedChange={(checked) => setMuted(checked === true)} />
              <T>Mute notifications for its messages</T>
            </label>
            <label className="flex items-center gap-2 text-sm">
              <Checkbox
                checked={rememberWholeConversation}
                onCheckedChange={(checked) => setRememberWholeConversation(checked === true)}
              />
              <T>Remember the whole conversation on its own runs</T>
            </label>
            <label className="flex items-center gap-2 text-sm">
              <Checkbox
                checked={watchAll}
                onCheckedChange={(checked) => setWatchAll(checked === true)}
              />
              <T>Watch all sessions on this machine</T>
            </label>
            <div className="flex min-h-8 items-center gap-3 text-sm">
              <label className="flex items-center gap-2">
                <Checkbox
                  checked={briefTime !== null}
                  onCheckedChange={(checked) =>
                    setBriefTime(checked === true ? DEFAULT_MORNING_BRIEF_TIME : null)
                  }
                />
                <T>Morning brief</T>
              </label>
              {briefTime === null ? null : (
                <Input
                  type="time"
                  className="w-32"
                  value={briefTime}
                  aria-label={gt`Morning brief time`}
                  aria-invalid={!briefValid}
                  onChange={(event) => setBriefTime(event.target.value)}
                />
              )}
            </div>
            {error === null ? null : (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            {confirmingDelete ? (
              <div className="space-y-2 rounded-lg border border-destructive/30 p-3">
                <p className="text-sm">
                  <T>Delete this bot and its routines? Its thread is archived.</T>
                </p>
                <label className="flex items-center gap-2 text-sm">
                  <Checkbox
                    checked={deleteFiles}
                    onCheckedChange={(checked) => setDeleteFiles(checked === true)}
                  />
                  <T>Also delete its files and memory</T>
                </label>
                <div className="flex gap-2">
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={saving || !canOperate}
                    onClick={remove}
                  >
                    <T>Delete bot</T>
                  </Button>
                  <Button variant="outline" size="sm" onClick={() => setConfirmingDelete(false)}>
                    <T>Keep it</T>
                  </Button>
                </div>
              </div>
            ) : null}
          </div>
        </DialogPanel>
        <DialogFooter>
          {confirmingDelete ? null : (
            <div className="me-auto">
              <Button
                variant="ghost-destructive"
                size="sm"
                onClick={() => setConfirmingDelete(true)}
              >
                <T>Delete…</T>
              </Button>
            </div>
          )}
          <Button variant="outline" size="sm" onClick={onClose}>
            <T>Cancel</T>
          </Button>
          <Button
            size="sm"
            disabled={saving || !canOperate || name.trim() === "" || !capValid || !briefValid}
            onClick={save}
          >
            <T>Save</T>
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}
