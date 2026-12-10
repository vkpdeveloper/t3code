import {
  BOT_PET_SPECIES,
  PROVIDER_SEND_TURN_MAX_IMAGE_BYTES,
  type BotPetId,
  type BotPetSpecies,
  type EnvironmentId,
} from "@t3tools/contracts";
import { useAtomValue } from "@effect/atom-react";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import { AsyncResult } from "effect/reactivity";
import { T, useGT, useMessages, type Msg } from "gt-react";
import { useId, useState } from "react";

import { botPetEnvironment } from "../../../state/botPets";
import { useAtomCommand } from "../../../state/use-atom-command";
import { Button } from "../../ui/button";
import {
  Dialog,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../../ui/dialog";
import { Input } from "../../ui/input";
import { Label } from "../../ui/label";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../../ui/select";
import { PET_DRAWING_UNAVAILABLE, PET_SPECIES_LABELS, petRequestFailureMessage } from "./petCopy";
import { PetJobProgress } from "./PetJobProgress";
import { PET_PHOTO_MIME_TYPES, uploadPetPhoto } from "./petPhotoUpload";
import { usePetJob } from "./usePetJobs";

interface Photo {
  readonly file: File;
  readonly previewUrl: string;
}

interface Machine {
  readonly environmentId: EnvironmentId;
  readonly label: string;
}

/** Null while it is asked, or when the machine's server is too old to say. */
function useDrawingAvailability(environmentId: EnvironmentId) {
  return AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.drawingAvailability({ environmentId, input: {} })),
    () => null,
  );
}

function MachineItem({ machine }: { readonly machine: Machine }) {
  const m = useMessages();
  const availability = useDrawingAvailability(machine.environmentId);
  const unavailable = availability === null || availability === "available" ? null : availability;
  return (
    <SelectItem value={machine.environmentId} disabled={unavailable !== null}>
      {machine.label}
      {unavailable === null ? null : (
        <span className="ms-2 text-muted-foreground">
          {m(PET_DRAWING_UNAVAILABLE[unavailable])}
        </span>
      )}
    </SelectItem>
  );
}

/** Makes a custom pet from a photo of the user's own animal. */
export function AddPetDialog({
  environmentId,
  machines,
  open,
  onOpenChange,
  onCreated,
}: {
  /** The bot's machine, picked to draw by default. */
  readonly environmentId: EnvironmentId;
  /** Connected machines with bots on, any of which may draw and keep the pet. */
  readonly machines: ReadonlyArray<Machine>;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** Called once the new pet is ready on the bot's machine. */
  readonly onCreated?: (petId: BotPetId) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {open ? (
        <AddPetDialogPopup
          environmentId={environmentId}
          machines={machines}
          onClose={() => onOpenChange(false)}
          {...(onCreated === undefined ? {} : { onCreated })}
        />
      ) : null}
    </Dialog>
  );
}

function AddPetDialogPopup({
  environmentId,
  machines,
  onClose,
  onCreated,
}: {
  readonly environmentId: EnvironmentId;
  readonly machines: ReadonlyArray<Machine>;
  readonly onClose: () => void;
  readonly onCreated?: (petId: BotPetId) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const id = useId();
  const [photo, setPhoto] = useState<Photo | null>(null);
  const [name, setName] = useState("");
  const [species, setSpecies] = useState<BotPetSpecies>("cat");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | Msg | null>(null);
  const [machineId, setMachineId] = useState(environmentId);
  const [started, setStarted] = useState<{
    readonly environmentId: EnvironmentId;
    readonly jobId: string;
  } | null>(null);
  const job = usePetJob(started?.environmentId ?? machineId, started?.jobId ?? null);
  const create = useAtomCommand(botPetEnvironment.create, { reportFailure: false });
  const availability = useDrawingAvailability(machineId);
  const unavailable = availability === null || availability === "available" ? null : availability;
  const machineLabel =
    machines.find((machine) => machine.environmentId === machineId)?.label ?? null;

  const choosePhoto = (file: File | undefined) => {
    setError(null);
    if (file === undefined) return;
    if (!PET_PHOTO_MIME_TYPES.includes(file.type.toLowerCase())) {
      setError(gt`Choose a PNG, JPEG, WebP or GIF photo.`);
      return;
    }
    if (file.size > PROVIDER_SEND_TURN_MAX_IMAGE_BYTES) {
      setError(gt`Choose a photo under 10 MB.`);
      return;
    }
    const reader = new FileReader();
    reader.addEventListener("load", () => {
      if (typeof reader.result === "string") setPhoto({ file, previewUrl: reader.result });
    });
    reader.readAsDataURL(file);
  };

  const submit = async () => {
    if (photo === null || name.trim() === "") return;
    setBusy(true);
    setError(null);
    const attachmentId = await uploadPetPhoto(machineId, photo.file);
    if (attachmentId === null) {
      setBusy(false);
      setError(gt`The photo could not be uploaded. Try again.`);
      return;
    }
    const result = await create({
      environmentId: machineId,
      input: { photoAttachmentId: attachmentId, name: name.trim(), species },
    });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    setStarted({ environmentId: machineId, jobId: result.value.id });
  };

  const ready = job?.status === "ready";
  const failed = job?.status === "failed";

  return (
    <DialogPopup className="sm:max-w-md">
      <form
        className="flex min-h-0 flex-col"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && job !== null) {
            // A pet drawn on another machine stays there, out of this bot's reach.
            if (started?.environmentId === environmentId) onCreated?.(job.petId);
            onClose();
            return;
          }
          void submit();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            <T>Add your own pet</T>
          </DialogTitle>
        </DialogHeader>
        <DialogPanel>
          {job === null || failed ? (
            <div className="flex flex-col gap-4">
              <div className="flex items-center gap-3">
                {photo === null ? (
                  <div className="size-16 shrink-0 rounded-md bg-muted" />
                ) : (
                  <img
                    src={photo.previewUrl}
                    alt={gt`Photo of your pet`}
                    className="size-16 shrink-0 rounded-md object-cover"
                  />
                )}
                <Button
                  type="button"
                  variant="outline"
                  disabled={busy}
                  render={<label htmlFor={`${id}-photo`} />}
                >
                  {photo === null ? <T>Choose a photo</T> : <T>Choose another photo</T>}
                </Button>
                <input
                  id={`${id}-photo`}
                  type="file"
                  accept={PET_PHOTO_MIME_TYPES.join(",")}
                  className="sr-only"
                  onChange={(event) => choosePhoto(event.target.files?.[0])}
                />
              </div>
              <Label className="flex flex-col items-stretch" htmlFor={`${id}-name`}>
                <T>Name</T>
                <Input
                  nativeInput
                  id={`${id}-name`}
                  required
                  maxLength={40}
                  value={name}
                  disabled={busy}
                  onChange={(event) => setName(event.target.value)}
                />
              </Label>
              <Label className="flex flex-col items-stretch" htmlFor={`${id}-species`}>
                <T>Species</T>
                <Select
                  value={species}
                  items={Object.fromEntries(
                    BOT_PET_SPECIES.map((value) => [value, m(PET_SPECIES_LABELS[value])]),
                  )}
                  onValueChange={(value) => {
                    const next = BOT_PET_SPECIES.find((candidate) => candidate === value);
                    if (next !== undefined) setSpecies(next);
                  }}
                  disabled={busy}
                >
                  <SelectTrigger id={`${id}-species`}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectPopup>
                    {BOT_PET_SPECIES.map((value) => (
                      <SelectItem key={value} value={value}>
                        {m(PET_SPECIES_LABELS[value])}
                      </SelectItem>
                    ))}
                  </SelectPopup>
                </Select>
              </Label>
              <Label className="flex flex-col items-stretch" htmlFor={`${id}-machine`}>
                <T>Drawn on</T>
                <Select
                  value={machineId}
                  items={Object.fromEntries(
                    machines.map((machine) => [machine.environmentId, machine.label]),
                  )}
                  onValueChange={(value) => {
                    const next = machines.find((machine) => machine.environmentId === value);
                    if (next !== undefined) setMachineId(next.environmentId);
                  }}
                  disabled={busy}
                >
                  <SelectTrigger id={`${id}-machine`}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectPopup>
                    {machines.map((machine) => (
                      <MachineItem key={machine.environmentId} machine={machine} />
                    ))}
                  </SelectPopup>
                </Select>
              </Label>
              {unavailable !== null ? (
                <p className="text-sm text-destructive">
                  {m(PET_DRAWING_UNAVAILABLE[unavailable])}
                </p>
              ) : machineId !== environmentId && machineLabel !== null ? (
                <p className="text-sm text-muted-foreground">
                  {gt`Only bots on ${{ machine: machineLabel }} can use this pet.`}
                </p>
              ) : null}
              {job !== null && failed ? (
                <PetJobProgress environmentId={started?.environmentId ?? machineId} job={job} />
              ) : null}
              {error === null ? null : (
                <p role="alert" className="text-sm text-destructive">
                  {m(error)}
                </p>
              )}
            </div>
          ) : (
            <PetJobProgress environmentId={started?.environmentId ?? machineId} job={job} />
          )}
        </DialogPanel>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            {job === null || failed ? <T>Cancel</T> : <T>Close</T>}
          </Button>
          {job === null || failed ? (
            <Button
              type="submit"
              disabled={busy || unavailable !== null || photo === null || name.trim() === ""}
            >
              {failed ? <T>Try again</T> : <T>Make my pet</T>}
            </Button>
          ) : ready ? (
            <Button type="submit">
              <T>Done</T>
            </Button>
          ) : null}
        </DialogFooter>
      </form>
    </DialogPopup>
  );
}
