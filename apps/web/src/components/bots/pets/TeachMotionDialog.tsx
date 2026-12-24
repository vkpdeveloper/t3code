import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_MAX_LEARNED_STATES,
  botPetMotionLabel,
  isBotPetJobActive,
  type BotPetId,
} from "@t3tools/contracts/botPets";
import { botPetStarterMotions } from "@t3tools/client-runtime/bots";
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
import { BotPetAvatar } from "../BotPetAvatar";
import { useBotPet, useBotPetList } from "../petRegistry";
import { PET_FAILURE_MESSAGES, petRequestFailureMessage } from "./petCopy";
import { PetFrames } from "./PetFrames";
import { PetJobProgress } from "./PetJobProgress";
import { useBotPetJobs, usePetJob } from "./usePetJobs";

/** Teaches a built-in or custom pet a new motion, and lets the user remove learned ones. */
export function TeachMotionDialog({
  environmentId,
  petId,
  open,
  onOpenChange,
}: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {open ? (
        <TeachMotionDialogPopup
          environmentId={environmentId}
          petId={petId}
          onClose={() => onOpenChange(false)}
        />
      ) : null}
    </Dialog>
  );
}

function TeachMotionDialogPopup({
  environmentId,
  petId,
  onClose,
}: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const id = useId();
  const [motion, setMotion] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | Msg | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState<string | null>(null);
  const pending = useBotPetJobs(environmentId, petId).find(
    (candidate) =>
      candidate.kind === "learn-motion" &&
      candidate.petId === petId &&
      isBotPetJobActive(candidate),
  );
  // A motion the bot asked for in chat shows here too, not only one taught from this dialog.
  const job = usePetJob(environmentId, jobId) ?? pending ?? null;
  const petDrawing =
    useBotPetJobs(environmentId, petId).find(
      (candidate) =>
        candidate.kind === "create-pet" &&
        candidate.petId === petId &&
        isBotPetJobActive(candidate),
    ) ?? null;
  const pet = useBotPet(environmentId, petId);
  const starters = botPetStarterMotions(useBotPetList(environmentId), petId);
  const drawMissing = useAtomCommand(botPetEnvironment.drawMissing, { reportFailure: false });
  const learnMotion = useAtomCommand(botPetEnvironment.learnMotion, { reportFailure: false });
  const forgetMotion = useAtomCommand(botPetEnvironment.forgetMotion, { reportFailure: false });
  const deletePet = useAtomCommand(botPetEnvironment.delete, { reportFailure: false });
  const atLimit = pet.learned.length >= BOT_PET_MAX_LEARNED_STATES;
  const drawing = job !== null && job.status !== "ready" && job.status !== "failed";

  const submit = async () => {
    if (motion.trim() === "" || atLimit) return;
    setBusy(true);
    setError(null);
    const result = await learnMotion({ environmentId, input: { petId, motion: motion.trim() } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    setMotion("");
    setJobId(result.value.id);
  };

  const drawRest = async () => {
    setBusy(true);
    setError(null);
    const result = await drawMissing({ environmentId, input: { petId } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
    }
  };

  const forget = async (stateId: string) => {
    setBusy(true);
    setError(null);
    const result = await forgetMotion({ environmentId, input: { petId, stateId } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
    }
  };

  const remove = async () => {
    setBusy(true);
    setError(null);
    const result = await deletePet({ environmentId, input: { petId } });
    setBusy(false);
    if (result._tag === "Failure") {
      setError(petRequestFailureMessage(squashAtomCommandFailure(result)));
      return;
    }
    onClose();
  };

  return (
    <DialogPopup className="sm:max-w-md">
      <form
        className="flex min-h-0 flex-col"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            <T>Teach a motion</T>
          </DialogTitle>
        </DialogHeader>
        <DialogPanel>
          <div className="flex flex-col gap-4">
            <div className="flex items-center gap-3">
              <BotPetAvatar
                pet={pet}
                state={previewing ?? "idle"}
                size={40}
                animate={previewing !== null}
              />
              <span className="min-w-0 truncate text-sm font-medium">{m(pet.label)}</span>
            </div>
            <Label className="flex flex-col items-stretch" htmlFor={`${id}-motion`}>
              <T>Motion or feeling</T>
              <Input
                nativeInput
                id={`${id}-motion`}
                placeholder={gt`Stretching, zoomies, begging`}
                maxLength={80}
                value={motion}
                disabled={busy || drawing || atLimit}
                onChange={(event) => setMotion(event.target.value)}
              />
            </Label>
            {atLimit || starters.length === 0 ? null : (
              <div className="flex flex-wrap gap-1.5">
                {starters.map((starter) => (
                  <Button
                    key={starter}
                    type="button"
                    size="xs-pill"
                    variant="outline"
                    disabled={busy || drawing}
                    onClick={() => setMotion(starter)}
                  >
                    {starter}
                  </Button>
                ))}
              </div>
            )}
            {petDrawing !== null ? (
              <PetJobProgress environmentId={environmentId} job={petDrawing} />
            ) : (pet.missing?.length ?? 0) > 0 ? (
              <div className="flex items-center justify-between gap-2">
                <p className="text-sm text-muted-foreground">
                  {gt`${{ count: pet.missing?.length ?? 0 }} motions not drawn yet`}
                </p>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={busy}
                  onClick={() => void drawRest()}
                >
                  <T>Draw them</T>
                </Button>
              </div>
            ) : null}
            {atLimit ? (
              <p className="text-sm text-muted-foreground">
                {m(PET_FAILURE_MESSAGES["learned-state-limit"])}
              </p>
            ) : null}
            {job === null ? null : <PetJobProgress environmentId={environmentId} job={job} />}
            {job?.status === "ready" && job.stateId !== undefined ? (
              <PetFrames environmentId={environmentId} petId={petId} stateId={job.stateId} />
            ) : null}
            {error === null ? null : (
              <p role="alert" className="text-sm text-destructive">
                {m(error)}
              </p>
            )}
            {pet.learned.length === 0 ? null : (
              <ul className="flex flex-col gap-1" onPointerLeave={() => setPreviewing(null)}>
                {pet.learned.map((stateId) => (
                  <li
                    key={stateId}
                    className="flex items-center justify-between gap-2 rounded-md px-1 text-sm hover:bg-accent"
                    onPointerEnter={() => setPreviewing(stateId)}
                  >
                    <span className="min-w-0 truncate">{botPetMotionLabel(stateId)}</span>
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost-destructive"
                      disabled={busy}
                      onFocus={() => setPreviewing(stateId)}
                      onBlur={() => setPreviewing(null)}
                      onClick={() => void forget(stateId)}
                    >
                      <T>Remove</T>
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </DialogPanel>
        <DialogFooter>
          {pet.custom ? (
            <div className="me-auto">
              <Button
                type="button"
                variant="ghost-destructive"
                disabled={busy || drawing}
                onClick={() => void remove()}
              >
                <T>Delete pet</T>
              </Button>
            </div>
          ) : null}
          <Button type="button" variant="outline" onClick={onClose}>
            <T>Close</T>
          </Button>
          <Button type="submit" disabled={busy || drawing || atLimit || motion.trim() === ""}>
            <T>Teach</T>
          </Button>
        </DialogFooter>
      </form>
    </DialogPopup>
  );
}
