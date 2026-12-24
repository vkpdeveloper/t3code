import { useAtom, useAtomValue } from "@effect/atom-react";
import { botPetTileProgress } from "@t3tools/client-runtime/botPetJobs";
import { botReadyNames, nextBotReadyName } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { environmentBotKey } from "@t3tools/client-runtime/state/bots";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  type Bot,
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_DAILY_RUN_CAP_MAX,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  BOT_REASONING_LEVELS,
  type BotReasoningLevel,
  type BotVoice,
} from "@t3tools/contracts/bot";
import { type BotPetId, isBuiltInBotPetId } from "@t3tools/contracts/botPets";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { Link, useNavigate } from "@tanstack/react-router";
import * as Atom from "effect/reactivity/Atom";
import { msg, T, useGT, useMessages } from "gt-react";
import { ChevronDownIcon, PawPrintIcon, PlusIcon, ShuffleIcon, Trash2Icon } from "~/lib/icons";
import { useId, useState } from "react";

import { requestConfirmDialog } from "../../confirmDialog";
import { appAtomRegistry } from "../../rpc/atomRegistry";
import { buildThreadRouteParams } from "../../threadRoutes";
import {
  useEnvironmentLabel,
  useEnvironments,
  usePrimaryEnvironmentId,
} from "../../state/environments";
import type { EnvironmentBot } from "../../state/botEntries";
import { botDialogAtom, openBotDialog, useBotCare, useEnvironmentBots } from "../../state/bots";
import { botPetEnvironment } from "../../state/botPets";
import { useQuietThreadShell } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "../ui/collapsible";
import {
  Dialog,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { DraftInput, DraftTextarea } from "../ui/draft-input";
import { Input } from "../ui/input";
import { Label } from "../ui/label";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../ui/select";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { Switch } from "../ui/switch";
import { Textarea } from "../ui/textarea";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { toastBotFailure } from "./botFailureToast";
import { BotMachinesNotReady } from "./BotMachinesNotReady";
import { BotModelPicker, useBotModelChoices } from "./BotModelField";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotVoiceField } from "./BotVoiceField";
import { BotWatchDialog } from "./BotWatchDialog";
import { BUILT_IN_PET_IDS, useBotPet, useBotPetList } from "./petRegistry";
import { AddPetDialog } from "./pets/AddPetDialog";
import { useAllPetJobs } from "./pets/usePetJobs";
import { TeachMotionDialog } from "./pets/TeachMotionDialog";
import { useStartBotMaker } from "./useStartBotMaker";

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
      <div role="radiogroup" aria-label={gt`Pet`} className="grid grid-cols-3 gap-2 sm:grid-cols-4">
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

interface BotCreateDraft {
  readonly environmentId: EnvironmentId | null;
  /** Null shows a ready name that fits the pet. */
  readonly name: string | null;
  readonly pet: BotPetId;
  readonly model: ModelSelection | null;
  readonly instructions: string;
  readonly antiJobs: string;
  readonly voice: BotVoice | null;
}

const EMPTY_BOT_DRAFT: BotCreateDraft = {
  environmentId: null,
  name: null,
  pet: BUILT_IN_PET_IDS[0]!,
  model: null,
  instructions: "",
  antiJobs: "",
  voice: null,
};

/** The bot being made. Closing the dialog keeps it until the bot is made or the app closes. */
const botCreateDraftAtom = Atom.make(EMPTY_BOT_DRAFT).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-create-draft"),
);

const JOB_EXAMPLES = [
  {
    label: msg("Watch my pull requests"),
    text: msg(
      "Keep an eye on my open pull requests. Tell me when one needs a review or a fix, in a line or two.",
    ),
  },
  {
    label: msg("Morning summary"),
    text: msg("Each morning, sum up what changed in my projects yesterday in a few bullet points."),
  },
  {
    label: msg("Fix failing tests"),
    text: msg("When tests fail, find out why and suggest a fix. Ask before changing any code."),
  },
];

/** Fields save when they lose focus, which closing the dialog does not make them do. */
function commitFocusedField() {
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

function BotCreateDialog({ onClose }: { readonly onClose: () => void }) {
  const environments = useBotEnvironments();
  const { environments: allEnvironments } = useEnvironments();
  const [draft, setDraft] = useAtom(botCreateDraftAtom);
  const chosen =
    environments.find((environment) => environment.environmentId === draft.environmentId) ??
    environments[0];
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (open) return;
        commitFocusedField();
        onClose();
      }}
    >
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>New bot</T>
          </DialogTitle>
        </DialogHeader>
        {chosen !== undefined ? (
          <BotCreateForm
            environments={environments}
            environmentId={chosen.environmentId}
            machine={chosen.label}
            draft={draft}
            onChange={(change) => setDraft((current) => ({ ...current, ...change }))}
            onClose={onClose}
          />
        ) : (
          <DialogPanel>
            {allEnvironments.length > 0 ? (
              <BotMachinesNotReady ready={environments} />
            ) : (
              <Button size="sm" render={<Link to="/settings/connections" />} onClick={onClose}>
                <T>Connect a machine</T>
              </Button>
            )}
          </DialogPanel>
        )}
      </DialogPopup>
    </Dialog>
  );
}

function BotCreateForm({
  environments,
  environmentId,
  machine,
  draft,
  onChange,
  onClose,
}: {
  readonly environments: ReturnType<typeof useBotEnvironments>;
  readonly environmentId: EnvironmentId;
  readonly machine: string;
  readonly draft: BotCreateDraft;
  readonly onChange: (change: Partial<BotCreateDraft>) => void;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const id = useId();
  const navigate = useNavigate();
  const startMaker = useStartBotMaker();
  const bots = useEnvironmentBots();
  const { environments: allEnvironments } = useEnvironments();
  const { defaultSelection } = useBotModelChoices(environmentId);
  const createBot = useAtomCommand(serverEnvironment.createBot);
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const takenNames = bots.map((entry) => entry.bot.name);
  const name = draft.name ?? nextBotReadyName(draft.pet, takenNames);
  const selection = draft.model ?? defaultSelection;
  const disabled = saving || !canCreate;

  const addExample = (text: string) => {
    const written = draft.instructions.trim();
    if (written.includes(text)) return;
    const replaces = written === "" || JOB_EXAMPLES.some((example) => m(example.text) === written);
    const next = replaces ? text : `${written}\n${text}`;
    if (next.length <= BOT_INSTRUCTIONS_MAX_LENGTH) onChange({ instructions: next });
  };

  const submit = async () => {
    if (selection === null || name.trim() === "") return;
    setSaving(true);
    setError(null);
    const result = await createBot({
      environmentId,
      input: {
        name: name.trim(),
        pet: draft.pet,
        instructions: draft.instructions.trim(),
        antiJobs: draft.antiJobs.trim(),
        modelSelection: selection,
        ...(draft.voice === null ? {} : { voice: draft.voice }),
      },
    });
    setSaving(false);
    if (result._tag === "Failure") {
      setError(
        errorDisplayMessage(squashAtomCommandFailure(result), m) ?? gt`Could not create the bot.`,
      );
      return;
    }
    onChange(EMPTY_BOT_DRAFT);
    onClose();
    void navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams(scopeThreadRef(environmentId, result.value.bot.threadId)),
    });
  };

  return (
    <>
      <DialogPanel>
        <Field label={gt`What it does`} htmlFor={`${id}-instructions`}>
          <Textarea
            id={`${id}-instructions`}
            value={draft.instructions}
            maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
            placeholder={gt`Its one job`}
            onChange={(event) => onChange({ instructions: event.target.value })}
          />
          <div className="flex flex-wrap gap-1.5">
            {JOB_EXAMPLES.map((example) => (
              <Button
                key={example.label}
                size="xs-pill"
                variant="outline"
                onClick={() => addExample(m(example.text))}
              >
                {m(example.label)}
              </Button>
            ))}
          </div>
        </Field>
        <Field label={gt`Pet`}>
          <PetPicker
            environmentId={environmentId}
            value={draft.pet}
            onChange={(pet) =>
              onChange({
                pet,
                // A ready name follows the pet; a typed one stays.
                ...(botReadyNames(draft.pet).includes(name) ? { name: null } : {}),
              })
            }
          />
        </Field>
        <Field label={gt`Name`} htmlFor={`${id}-name`}>
          <div className="flex gap-1.5">
            <Input
              id={`${id}-name`}
              value={name}
              maxLength={BOT_NAME_MAX_LENGTH}
              onChange={(event) => onChange({ name: event.target.value })}
            />
            <SharedTooltipTrigger
              render={
                <Button
                  size="icon"
                  variant="outline"
                  aria-label={gt`Another name`}
                  onClick={() => onChange({ name: nextBotReadyName(draft.pet, takenNames, name) })}
                />
              }
              label={gt`Another name`}
            >
              <ShuffleIcon />
            </SharedTooltipTrigger>
          </div>
        </Field>
        <Collapsible>
          <CollapsibleTrigger
            render={<Button size="sm" variant="ghost-muted" className="group/more -ms-2.5" />}
          >
            <T context="opens the rest of a form">More</T>
            <ChevronDownIcon className="transition-transform group-data-panel-open/more:rotate-180" />
          </CollapsibleTrigger>
          <CollapsiblePanel>
            <div className="space-y-4 pt-3">
              <Field label={gt`How it talks`} htmlFor={`${id}-voice`}>
                <BotVoiceField
                  id={`${id}-voice`}
                  value={draft.voice}
                  onChange={(voice) => onChange({ voice })}
                  disabled={disabled}
                />
              </Field>
              <Field label={gt`Things it must not do`} htmlFor={`${id}-anti-jobs`}>
                <Textarea
                  id={`${id}-anti-jobs`}
                  value={draft.antiJobs}
                  maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
                  onChange={(event) => onChange({ antiJobs: event.target.value })}
                />
              </Field>
              {allEnvironments.length > 1 ? (
                <Field label={gt`Machine`}>
                  <Select
                    value={environmentId}
                    items={Object.fromEntries(
                      environments.map((environment) => [
                        environment.environmentId,
                        environment.label,
                      ]),
                    )}
                    onValueChange={(next) =>
                      onChange({
                        environmentId: next as EnvironmentId,
                        model: null,
                        // A pet of the user's own lives on one machine.
                        ...(isBuiltInBotPetId(draft.pet) ? {} : { pet: EMPTY_BOT_DRAFT.pet }),
                      })
                    }
                  >
                    <SelectTrigger aria-label={gt`Machine`}>
                      <SelectValue />
                    </SelectTrigger>
                    <SelectPopup>
                      {environments.map((environment) => (
                        <SelectItem
                          key={environment.environmentId}
                          value={environment.environmentId}
                        >
                          {environment.label}
                        </SelectItem>
                      ))}
                    </SelectPopup>
                  </Select>
                  <BotMachinesNotReady ready={environments} />
                </Field>
              ) : null}
              <Field label={gt`Model`}>
                <BotModelPicker
                  environmentId={environmentId}
                  value={draft.model}
                  onChange={(model) => onChange({ model })}
                  disabled={disabled}
                />
              </Field>
            </div>
          </CollapsiblePanel>
        </Collapsible>
        {selection === null ? (
          <div className="flex flex-wrap items-center gap-2 text-sm">
            <p>{gt`Sign in to Claude, Codex or another agent on ${{ machine }} first.`}</p>
            <Button
              size="xs"
              variant="outline"
              render={<Link to="/settings/providers" />}
              onClick={onClose}
            >
              <T>Sign in</T>
            </Button>
          </div>
        ) : (
          <p className="text-muted-foreground text-xs">
            {gt`It can read and change files on ${{ machine }}.`}
          </p>
        )}
        {error === null ? null : (
          <p role="alert" className="text-destructive text-sm">
            {error}
          </p>
        )}
      </DialogPanel>
      <DialogFooter>
        <Button
          variant="outline"
          size="sm"
          className="sm:me-auto"
          disabled={disabled || selection === null}
          onClick={() => {
            onClose();
            void startMaker(environmentId);
          }}
        >
          <T>Create with chat</T>
        </Button>
        <Button
          size="sm"
          disabled={disabled || name.trim() === "" || selection === null}
          onClick={() => void submit()}
        >
          <T>Create bot</T>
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
      aria-label={gt`How hard it thinks`}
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

type BotSettings = Pick<
  Bot,
  | "name"
  | "pet"
  | "instructions"
  | "antiJobs"
  | "voice"
  | "modelSelection"
  | "routineModelSelection"
  | "reasoningLimit"
  | "dailyRunCap"
  | "rememberWholeConversation"
  | "muted"
  | "quietHours"
  | "watchAll"
>;

type TypedBotSettings = Partial<Pick<BotSettings, "name" | "instructions" | "antiJobs" | "voice">>;

/** Typed settings that failed to save, by bot. They outlive the dialog, which sends them again. */
const unsavedBotSettingsAtom = Atom.family((key: string) =>
  Atom.make<TypedBotSettings>({}).pipe(
    Atom.keepAlive,
    Atom.withLabel(`web-bot-unsaved-settings:${key}`),
  ),
);

const typedSettings = ({
  name,
  instructions,
  antiJobs,
  voice,
}: Partial<BotSettings>): TypedBotSettings => ({
  ...(name === undefined ? {} : { name }),
  ...(instructions === undefined ? {} : { instructions }),
  ...(antiJobs === undefined ? {} : { antiJobs }),
  ...(voice === undefined ? {} : { voice }),
});

const DEFAULT_QUIET_HOURS = { from: "22:00", to: "08:00" };

function SettingsGroup({
  title,
  children,
}: {
  readonly title: string;
  readonly children: React.ReactNode;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="space-y-4 border-border border-t pt-4">
      <h3 id={id} className="font-medium text-muted-foreground text-xs">
        {title}
      </h3>
      {children}
    </section>
  );
}

function SwitchRow({
  label,
  checked,
  disabled,
  onChange,
}: {
  readonly label: string;
  readonly checked: boolean;
  readonly disabled: boolean;
  readonly onChange: (checked: boolean) => void;
}) {
  return (
    <label className="flex min-h-8 items-center justify-between gap-3 text-sm">
      {label}
      <Switch
        checked={checked}
        disabled={disabled}
        onCheckedChange={(next) => onChange(Boolean(next))}
      />
    </label>
  );
}

/** Every change saves as it is made, like the rest of the app's settings. */
function BotSettingsDialog({
  entry,
  onClose,
}: {
  readonly entry: EnvironmentBot;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const id = useId();
  const navigate = useNavigate();
  const { bot, environmentId } = entry;
  const unsavedAtom = unsavedBotSettingsAtom(environmentBotKey(environmentId, bot.id));
  const [unsaved, setUnsaved] = useAtom(unsavedAtom);
  // What was changed here, shown before the server has it.
  const [sending, setSending] = useState<ReadonlyArray<Partial<BotSettings>>>([]);
  const [saved, setSaved] = useState(bot);
  const chat = useQuietThreadShell(scopeThreadRef(environmentId, bot.threadId));
  // A save's reply can come before the list of bots has the change.
  const known = saved.updatedAt > bot.updatedAt ? saved : bot;
  const shown: BotSettings = Object.assign(
    { ...known, modelSelection: chat?.modelSelection ?? known.modelSelection, ...unsaved },
    ...sending,
  );
  const [teaching, setTeaching] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const machine = useEnvironmentLabel(environmentId);
  const hasQuietHours = useBotCare(environmentId);
  const updateBot = useAtomCommand(serverEnvironment.updateBot);
  const setChatModel = useAtomCommand(threadEnvironment.updateMetadata);
  const deleteBot = useAtomCommand(serverEnvironment.deleteBot);
  const canTeach = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const canDelete = useAtomValue(serverEnvironment.deleteBot.permissionAtom(environmentId));
  const disabled = !canUpdate;

  const save = async (change: Partial<Omit<BotSettings, "modelSelection">>) => {
    setUnsaved((current) =>
      Object.fromEntries(Object.entries(current).filter(([key]) => !(key in change))),
    );
    setSending((current) => [...current, change]);
    const result = await updateBot({ environmentId, input: { botId: bot.id, ...change } });
    if (result._tag === "Success") setSaved(result.value.bot);
    else setUnsaved((current) => ({ ...typedSettings(change), ...current }));
    setSending((current) => current.filter((other) => other !== change));
    toastBotFailure(gt`Could not save it`, result, m);
  };
  const saveChatModel = async (modelSelection: ModelSelection) => {
    const change = { modelSelection };
    setSending((current) => [...current, change]);
    const result = await setChatModel({
      environmentId,
      input: { threadId: bot.threadId, ...change },
    });
    setSending((current) => current.filter((other) => other !== change));
    toastBotFailure(gt`Could not save it`, result, m);
  };
  const saveCap = (text: string) => {
    const value = text === "" ? null : Number.parseInt(text, 10);
    void save({
      dailyRunCap: value === null ? null : Math.min(Math.max(value, 1), BOT_DAILY_RUN_CAP_MAX),
    });
  };
  const saveQuietHours = (hours: { readonly from: string; readonly to: string } | null) =>
    void save({
      quietHours:
        hours === null
          ? null
          : { ...hours, timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC" },
    });

  const close = () => {
    commitFocusedField();
    // Read here, since the field above may just have sent a newer text.
    const left = appAtomRegistry.get(unsavedAtom);
    if (Object.keys(left).length > 0) void save(left);
    onClose();
  };

  const remove = async () => {
    let deleteFiles = false;
    const confirmed = await requestConfirmDialog(
      gt`Delete ${{ name: bot.name }}? Its routines go too. Its chat is archived.`,
      {
        variant: "destructive",
        confirmLabel: gt`Delete bot`,
        details: (
          <label className="flex items-center gap-2 text-sm">
            <Checkbox
              onCheckedChange={(checked) => {
                deleteFiles = checked === true;
              }}
            />
            <T>Also delete its files and memory</T>
          </label>
        ),
      },
    );
    if (confirmed !== true) return;
    setDeleting(true);
    const result = await deleteBot({ environmentId, input: { botId: bot.id, deleteFiles } });
    setDeleting(false);
    if (result._tag === "Failure") {
      toastBotFailure(gt`Could not delete the bot.`, result, m);
      return;
    }
    onClose();
    void navigate({ to: "/" });
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : close())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Bot settings</T>
          </DialogTitle>
        </DialogHeader>
        <DialogPanel>
          <Field label={gt`Name`} htmlFor={`${id}-name`}>
            <DraftInput
              id={`${id}-name`}
              value={shown.name}
              maxLength={BOT_NAME_MAX_LENGTH}
              disabled={disabled}
              onCommit={(name) => {
                if (name.trim() !== "") void save({ name: name.trim() });
              }}
            />
          </Field>
          <Field label={gt`Pet`}>
            <PetPicker
              environmentId={environmentId}
              value={shown.pet}
              onChange={(pet) => void save({ pet })}
            />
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
              petId={shown.pet}
              open={teaching}
              onOpenChange={setTeaching}
            />
          </Field>
          <Field label={gt`What it does`} htmlFor={`${id}-instructions`}>
            <DraftTextarea
              id={`${id}-instructions`}
              value={shown.instructions}
              maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
              disabled={disabled}
              onCommit={(instructions) => void save({ instructions: instructions.trim() })}
            />
          </Field>
          <Field label={gt`How it talks`} htmlFor={`${id}-voice`}>
            <BotVoiceField
              id={`${id}-voice`}
              value={shown.voice}
              disabled={disabled}
              onChange={(voice) => void save({ voice })}
            />
          </Field>
          <Field label={gt`Things it must not do`} htmlFor={`${id}-anti-jobs`}>
            <DraftTextarea
              id={`${id}-anti-jobs`}
              value={shown.antiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              disabled={disabled}
              onCommit={(antiJobs) => void save({ antiJobs: antiJobs.trim() })}
            />
          </Field>
          <SettingsGroup title={gt({ context: "a bot's settings for its chat" })`Chat`}>
            <Field label={gt`Model for chat`}>
              <BotModelPicker
                environmentId={environmentId}
                value={shown.modelSelection}
                onChange={(model) => void saveChatModel(model)}
                disabled={disabled}
                ariaLabel={gt`Model for chat`}
              />
            </Field>
          </SettingsGroup>
          <SettingsGroup title={gt`When it works alone`}>
            <Field label={gt`Model`}>
              <div className="flex flex-wrap items-center gap-2">
                <BotModelPicker
                  environmentId={environmentId}
                  value={shown.routineModelSelection ?? shown.modelSelection}
                  onChange={(routineModelSelection) => void save({ routineModelSelection })}
                  disabled={disabled}
                  ariaLabel={gt`Model when it works alone`}
                />
                {shown.routineModelSelection === null ? null : (
                  <Button
                    variant="ghost-muted"
                    size="sm"
                    disabled={disabled}
                    onClick={() => void save({ routineModelSelection: null })}
                  >
                    <T>Same as chat</T>
                  </Button>
                )}
              </div>
            </Field>
            <Field label={gt`How hard it thinks`}>
              <BotReasoningLimitField
                value={shown.reasoningLimit}
                onChange={(reasoningLimit) => void save({ reasoningLimit })}
                disabled={disabled}
              />
            </Field>
            <Field label={gt`Most runs per day`} htmlFor={`${id}-cap`}>
              <div className="flex items-center gap-3">
                <DraftInput
                  id={`${id}-cap`}
                  className="w-32"
                  inputMode="numeric"
                  value={shown.dailyRunCap === null ? "" : String(shown.dailyRunCap)}
                  placeholder={gt`No limit`}
                  disabled={disabled}
                  normalizeDraft={(_previous, next) => next.replace(/\D/gu, "")}
                  onCommit={saveCap}
                />
                {bot.runsToday === undefined ? null : (
                  <span className="text-muted-foreground text-sm tabular-nums">
                    {gt`${{ count: bot.runsToday }} today`}
                  </span>
                )}
              </div>
            </Field>
            <SwitchRow
              label={gt`Keeps the whole chat in mind`}
              checked={shown.rememberWholeConversation}
              disabled={disabled}
              onChange={(rememberWholeConversation) => void save({ rememberWholeConversation })}
            />
          </SettingsGroup>
          <SettingsGroup title={gt`Notifications`}>
            <SwitchRow
              label={gt({ context: "turns a bot's notifications off" })`Mute`}
              checked={shown.muted}
              disabled={disabled}
              onChange={(muted) => void save({ muted })}
            />
            {hasQuietHours ? (
              <div className="space-y-2">
                <SwitchRow
                  label={gt`Quiet hours`}
                  checked={shown.quietHours !== null}
                  disabled={disabled}
                  onChange={(on) => saveQuietHours(on ? DEFAULT_QUIET_HOURS : null)}
                />
                {shown.quietHours === null ? null : (
                  <QuietHoursTimes
                    hours={shown.quietHours}
                    disabled={disabled}
                    onChange={saveQuietHours}
                  />
                )}
              </div>
            ) : null}
          </SettingsGroup>
          <SettingsGroup title={gt({ context: "which sessions a bot follows" })`Watching`}>
            <SwitchRow
              label={gt`Follow every session on this machine`}
              checked={shown.watchAll !== "off"}
              disabled={disabled}
              onChange={(on) => void save({ watchAll: on ? "machine" : "off" })}
            />
          </SettingsGroup>
          <div className="space-y-4 border-border border-t pt-4">
            <div className="flex min-h-8 items-center justify-between gap-3 text-sm">
              <T>Machine</T>
              <span className="min-w-0 truncate text-muted-foreground">{machine}</span>
            </div>
            <Button
              variant="ghost-destructive"
              size="sm"
              className="-ms-2.5"
              disabled={deleting || !canDelete}
              onClick={() => void remove()}
            >
              <Trash2Icon />
              <T>Delete bot</T>
            </Button>
          </div>
        </DialogPanel>
      </DialogPopup>
    </Dialog>
  );
}

function QuietHoursTimes({
  hours,
  disabled,
  onChange,
}: {
  readonly hours: { readonly from: string; readonly to: string };
  readonly disabled: boolean;
  readonly onChange: (hours: { readonly from: string; readonly to: string }) => void;
}) {
  const gt = useGT();
  const { from, to } = hours;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <DraftInput
        type="time"
        className="w-32"
        value={from}
        disabled={disabled}
        aria-label={gt`Quiet hours start`}
        onCommit={(next) => {
          if (next !== "") onChange({ from: next, to });
        }}
      />
      <span aria-hidden className="text-muted-foreground">
        -
      </span>
      <DraftInput
        type="time"
        className="w-32"
        value={to}
        disabled={disabled}
        aria-label={gt`Quiet hours end`}
        onCommit={(next) => {
          if (next !== "") onChange({ from, to: next });
        }}
      />
    </div>
  );
}
