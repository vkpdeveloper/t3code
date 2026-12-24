import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Cause from "effect/Cause";
import { T, useGT } from "gt-react";
import { useState } from "react";

import { machinesEnvironment } from "../../state/machines";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import {
  Dialog,
  DialogClose,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { Input } from "../ui/input";
import { Label } from "../ui/label";

// The popup unmounts when closed, so each open starts empty.
function AddSshMachineForm({
  environmentId,
  onAdded,
}: {
  readonly environmentId: EnvironmentId;
  readonly onAdded: () => void;
}) {
  const gt = useGT();
  const [target, setTarget] = useState("");
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const add = useAtomCommand(machinesEnvironment.add, { reportFailure: false });
  const trimmed = target.trim();
  const canAdd = !adding && /^[^\s-][^\s]*$/.test(trimmed);

  const submit = async () => {
    if (!canAdd) return;
    setAdding(true);
    setError(null);
    const result = await add({ environmentId, input: { target: trimmed } });
    setAdding(false);
    if (AsyncResult.isSuccess(result)) {
      onAdded();
      return;
    }
    if (AsyncResult.isFailure(result)) {
      const failure = Cause.findErrorOption(result.cause);
      setError(failure._tag === "Some" ? failure.value.message : gt`Could not add the machine.`);
    }
  };

  return (
    <form
      className="flex min-h-0 flex-col"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <DialogHeader>
        <DialogTitle>
          <T>Add SSH machine</T>
        </DialogTitle>
      </DialogHeader>
      <DialogPanel>
        <div className="grid gap-1.5">
          <Label htmlFor="ssh-machine-target">
            <T>SSH host</T>
          </Label>
          <Input
            id="ssh-machine-target"
            value={target}
            onChange={(event) => setTarget(event.target.value)}
            placeholder={gt`user@host or an SSH config name`}
            disabled={adding}
            autoComplete="off"
            spellCheck={false}
            autoFocus
          />
          <p className="text-sm text-muted-foreground">
            {error ?? gt`Installs a small agent there that reports load. Key-based SSH only.`}
          </p>
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button type="button" variant="outline" />}>
          <T>Cancel</T>
        </DialogClose>
        <Button type="submit" disabled={!canAdd}>
          {adding ? gt`Installing…` : gt`Add`}
        </Button>
      </DialogFooter>
    </form>
  );
}

/** Adds a machine without T3 Code, reached over SSH from `environmentId`. */
export function AddSshMachineDialog({
  open,
  onOpenChange,
  environmentId,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly environmentId: EnvironmentId;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogPopup className="max-w-md">
        <AddSshMachineForm environmentId={environmentId} onAdded={() => onOpenChange(false)} />
      </DialogPopup>
    </Dialog>
  );
}
