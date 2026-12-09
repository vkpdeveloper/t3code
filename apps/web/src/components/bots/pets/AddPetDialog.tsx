import {
  BOT_PET_SPECIES,
  PROVIDER_SEND_TURN_MAX_IMAGE_BYTES,
  type BotPetId,
  type BotPetSpecies,
  type EnvironmentId,
} from "@t3tools/contracts";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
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
import { PET_SPECIES_LABELS, petRequestFailureMessage } from "./petCopy";
import { PetJobProgress } from "./PetJobProgress";
import { PET_PHOTO_MIME_TYPES, uploadPetPhoto } from "./petPhotoUpload";
import { usePetJob } from "./usePetJobs";

interface Photo {
  readonly file: File;
  readonly previewUrl: string;
}

/** Makes a custom pet from a photo of the user's own animal. */
export function AddPetDialog({
  environmentId,
  open,
  onOpenChange,
  onCreated,
}: {
  readonly environmentId: EnvironmentId;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** Called once the new pet is ready. */
  readonly onCreated?: (petId: BotPetId) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {open ? (
        <AddPetDialogPopup
          environmentId={environmentId}
          onClose={() => onOpenChange(false)}
          {...(onCreated === undefined ? {} : { onCreated })}
        />
      ) : null}
    </Dialog>
  );
}

function AddPetDialogPopup({
  environmentId,
  onClose,
  onCreated,
}: {
  readonly environmentId: EnvironmentId;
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
  const [jobId, setJobId] = useState<string | null>(null);
  const job = usePetJob(environmentId, jobId);
  const create = useAtomCommand(botPetEnvironment.create, { reportFailure: false });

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
    const attachmentId = await uploadPetPhoto(environmentId, photo.file);
    if (attachmentId === null) {
      setBusy(false);
      setError(gt`The photo could not be uploaded. Try again.`);
      return;
    }
    const result = await create({
      environmentId,
      input: { photoAttachmentId: attachmentId, name: name.trim(), species },
    });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    setJobId(result.value.id);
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
            onCreated?.(job.petId);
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
              {job !== null && failed ? <PetJobProgress job={job} /> : null}
              {error === null ? null : (
                <p role="alert" className="text-sm text-destructive">
                  {m(error)}
                </p>
              )}
            </div>
          ) : (
            <PetJobProgress job={job} />
          )}
        </DialogPanel>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            {job === null || failed ? <T>Cancel</T> : <T>Close</T>}
          </Button>
          {job === null || failed ? (
            <Button type="submit" disabled={busy || photo === null || name.trim() === ""}>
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
