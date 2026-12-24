import { useAtomValue } from "@effect/atom-react";
import { type BotSecretSummary, botSecretNameProblem } from "@t3tools/contracts/botSecrets";
import { T, useGT, useMessages, Var } from "gt-react";
import { PencilIcon, Trash2Icon } from "~/lib/icons";
import { useState } from "react";

import { useClientSettings } from "../../hooks/useSettings";
import type { EnvironmentBot } from "../../state/botEntries";
import { botSecretEnvironment } from "../../state/botSecrets";
import { useEnvironmentQuery } from "../../state/query";
import { useAtomCommand } from "../../state/use-atom-command";
import { formatShortTimestamp } from "../../timestampFormat";
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "../ui/alert-dialog";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { toastBotFailure } from "./botFailureToast";

/** A bot's secrets by name. Values go in and never come back out. */
export function BotSecretsSection({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const target = { environmentId: entry.environmentId, input: { botId: entry.bot.id } };
  const secrets = useEnvironmentQuery(botSecretEnvironment.list(target));
  const setSecret = useAtomCommand(botSecretEnvironment.set);
  const canOperate = useAtomValue(botSecretEnvironment.set.permissionAtom(entry.environmentId));
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const nameProblem = name === "" ? null : botSecretNameProblem(name);
  const add = async () => {
    if (name === "" || value === "" || nameProblem !== null) return;
    const result = await setSecret({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name, value },
    });
    if (result._tag === "Success") {
      setName("");
      setValue("");
    } else {
      toastBotFailure(gt`Could not save the secret`, result, m);
    }
  };
  return (
    <div className="space-y-2">
      {secrets.error ? <p className="text-xs text-destructive">{secrets.error}</p> : null}
      {secrets.data?.secrets.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          <T>No secrets yet. The bot uses them by name in its commands.</T>
        </p>
      ) : null}
      <ul className="space-y-1">
        {secrets.data?.secrets.map((secret) => (
          <SecretRow key={secret.name} entry={entry} secret={secret} canOperate={canOperate} />
        ))}
      </ul>
      {canOperate ? (
        <form
          className="space-y-1.5"
          onSubmit={(event) => {
            event.preventDefault();
            void add();
          }}
        >
          <Input
            size="sm"
            value={name}
            aria-label={gt`Secret name`}
            placeholder={gt`NAME, like GITHUB_TOKEN`}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setName(event.target.value.toUpperCase())}
          />
          <div className="flex gap-1.5">
            <Input
              size="sm"
              type="password"
              value={value}
              aria-label={gt`Secret value`}
              placeholder={gt`Value`}
              autoComplete="off"
              onChange={(event) => setValue(event.target.value)}
            />
            <Button
              size="sm"
              type="submit"
              disabled={name === "" || value === "" || nameProblem !== null}
            >
              <T>Add</T>
            </Button>
          </div>
          {nameProblem === null ? null : (
            <p className="text-xs text-destructive">
              <T>
                Use capitals, digits and underscores, like GITHUB_TOKEN, and not a name the agent
                uses itself.
              </T>
            </p>
          )}
        </form>
      ) : null}
    </div>
  );
}

function SecretRow({
  entry,
  secret,
  canOperate,
}: {
  readonly entry: EnvironmentBot;
  readonly secret: BotSecretSummary;
  readonly canOperate: boolean;
}) {
  const gt = useGT();
  const m = useMessages();
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const setSecret = useAtomCommand(botSecretEnvironment.set);
  const deleteSecret = useAtomCommand(botSecretEnvironment.delete);
  const [replacing, setReplacing] = useState<string | null>(null);
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const target = { environmentId: entry.environmentId };
  const secretName = secret.name;
  if (replacing !== null) {
    return (
      <li>
        <form
          className="flex gap-1.5"
          onSubmit={async (event) => {
            event.preventDefault();
            if (replacing === "") return;
            const result = await setSecret({
              ...target,
              input: { botId: entry.bot.id, name: secret.name, value: replacing },
            });
            if (result._tag === "Success") setReplacing(null);
            else toastBotFailure(gt`Could not save the secret`, result, m);
          }}
        >
          <Input
            size="sm"
            type="password"
            value={replacing}
            autoFocus
            autoComplete="off"
            aria-label={gt`New value for ${{ secretName }}`}
            placeholder={gt`New value for ${{ secretName }}`}
            onChange={(event) => setReplacing(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") setReplacing(null);
            }}
          />
          <Button size="sm" type="submit" disabled={replacing === ""}>
            <T>Save</T>
          </Button>
        </form>
      </li>
    );
  }
  return (
    <li className="flex items-center gap-1 text-xs">
      <span className="min-w-0 flex-1 truncate font-mono">{secret.name}</span>
      <span className="shrink-0 text-muted-foreground">
        {formatShortTimestamp(secret.updatedAt, timestampFormat)}
      </span>
      {canOperate ? (
        <>
          <Button
            size="icon-xs"
            variant="ghost-muted"
            aria-label={gt`Replace ${{ secretName }}`}
            onClick={() => setReplacing("")}
          >
            <PencilIcon />
          </Button>
          <Button
            size="icon-xs"
            variant="ghost-destructive"
            aria-label={gt`Delete ${{ secretName }}`}
            onClick={() => setConfirmingDelete(true)}
          >
            <Trash2Icon />
          </Button>
          <AlertDialog open={confirmingDelete} onOpenChange={setConfirmingDelete}>
            <AlertDialogPopup>
              <AlertDialogHeader>
                <AlertDialogTitle>
                  <T>
                    Delete <Var>{secret.name}</Var>?
                  </T>
                </AlertDialogTitle>
                <AlertDialogDescription>
                  <T>The bot's commands stop getting it.</T>
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogClose render={<Button variant="outline" />}>
                  <T>Cancel</T>
                </AlertDialogClose>
                <Button
                  variant="destructive"
                  onClick={async () => {
                    const result = await deleteSecret({
                      ...target,
                      input: { botId: entry.bot.id, name: secret.name },
                    });
                    if (result._tag === "Success") setConfirmingDelete(false);
                    else toastBotFailure(gt`Could not delete the secret`, result, m);
                  }}
                >
                  <T>Delete</T>
                </Button>
              </AlertDialogFooter>
            </AlertDialogPopup>
          </AlertDialog>
        </>
      ) : null}
    </li>
  );
}
