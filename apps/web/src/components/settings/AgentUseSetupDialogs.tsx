import {
  CUA_DRIVER_INSTALL_COMMAND,
  type EnvironmentId,
  isBrowserUseError,
  isComputerUseError,
} from "@t3tools/contracts";
import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { useAtomValue } from "@effect/atom-react";
import { T, useGT, Var } from "gt-react";
import { type ReactNode, useState } from "react";

import { useCopyToClipboard } from "~/hooks/useCopyToClipboard";
import { AlertTriangleIcon, CircleCheckIcon } from "~/lib/icons";
import { useServerConfigs } from "~/state/entities";
import { previewEnvironment } from "~/state/preview";
import { useEnvironmentQuery } from "~/state/query";
import { serverEnvironment } from "~/state/server";
import { useAtomCommand } from "~/state/use-atom-command";
import { Button } from "../ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "../ui/select";

export interface SetupEnvironment {
  readonly environmentId: EnvironmentId;
  readonly label: string;
}

/** Shown only when the scope holds more than one machine; each has its own permissions. */
function EnvironmentPicker({
  environments,
  value,
  onChange,
}: {
  readonly environments: ReadonlyArray<SetupEnvironment>;
  readonly value: EnvironmentId;
  readonly onChange: (environmentId: EnvironmentId) => void;
}) {
  const gt = useGT();
  if (environments.length < 2) return null;
  return (
    <Select
      value={value}
      onValueChange={(next) => {
        const chosen = environments.find((environment) => environment.environmentId === next);
        if (chosen) onChange(chosen.environmentId);
      }}
    >
      <SelectTrigger size="sm" className="mb-3 w-full" aria-label={gt`Machine`}>
        <SelectValue>
          {environments.find((environment) => environment.environmentId === value)?.label}
        </SelectValue>
      </SelectTrigger>
      <SelectPopup align="start" alignItemWithTrigger={false}>
        {environments.map((environment) => (
          <SelectItem key={environment.environmentId} value={environment.environmentId}>
            {environment.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

export function ComputerUseSetupDialog({
  environments,
  onClose,
}: {
  readonly environments: ReadonlyArray<SetupEnvironment>;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const [environmentId, setEnvironmentId] = useState(environments[0]!.environmentId);
  const environment =
    environments.find((candidate) => candidate.environmentId === environmentId) ?? environments[0]!;
  const status = useEnvironmentQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId, input: {} }),
  );
  const canInstall = useAtomValue(
    previewEnvironment.computerUseInstall.permissionAtom(environmentId),
  );
  const canAllow = useAtomValue(previewEnvironment.computerUseAllow.permissionAtom(environmentId));
  const install = useAtomCommand(previewEnvironment.computerUseInstall, { reportFailure: false });
  const allow = useAtomCommand(previewEnvironment.computerUseAllow, { reportFailure: false });
  const runCheck = useAtomCommand(previewEnvironment.computerUseCheck, { reportFailure: false });
  const { copyToClipboard, isCopied } = useCopyToClipboard();
  const [running, setRunning] = useState<"install" | "allow" | "check" | null>(null);
  const [worked, setWorked] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const installed = status.data?.installed === true;
  const allowed = status.data?.accessibility === true && status.data.screenRecording === true;
  // Servers from before Cua Driver report no install state.
  const outdated = status.data?.installed === null;

  const run = async (
    step: "install" | "allow" | "check",
    send: () => Promise<AtomCommandResult<unknown, unknown>>,
  ) => {
    setError(null);
    setRunning(step);
    const result = await send();
    setRunning(null);
    status.refresh();
    if (result._tag === "Success") return true;
    if (!isAtomCommandInterrupted(result)) {
      const cause = squashAtomCommandFailure(result);
      setError(
        isComputerUseError(cause)
          ? cause.detail
          : gt`Could not reach ${{ machine: environment.label }}.`,
      );
    }
    return false;
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Set up Computer Use</T>
          </DialogTitle>
          <DialogDescription>
            {gt`Agents use the apps on ${{ machine: environment.label }} through Cua Driver, a free, open source app. It works in the background, even with apps on other Spaces.`}
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <EnvironmentPicker
            environments={environments}
            value={environmentId}
            onChange={setEnvironmentId}
          />
          {outdated ? (
            <p className="flex items-start gap-2 text-xs text-muted-foreground">
              <AlertTriangleIcon
                className="mt-0.5 size-3.5 shrink-0 text-warning"
                aria-hidden="true"
              />
              {gt`Update T3 Code on ${{ machine: environment.label }} to set up Computer Use.`}
            </p>
          ) : (
            <div className="space-y-2">
              <SetupStep
                title={gt`Install Cua Driver`}
                detail={
                  installed
                    ? null
                    : running === "install"
                      ? gt`Installing. This can take a minute.`
                      : gt`Or copy the command to run it in Terminal.`
                }
                done={installed}
                doneLabel={gt({ context: "install state" })`Installed`}
              >
                <Button
                  size="xs"
                  variant="outline"
                  aria-label={gt`Copy install command`}
                  onClick={() => copyToClipboard(CUA_DRIVER_INSTALL_COMMAND, undefined)}
                >
                  {isCopied ? <T context="clipboard state">Copied</T> : <T context="verb">Copy</T>}
                </Button>
                <Button
                  size="xs"
                  variant="outline"
                  disabled={!canInstall || running !== null || !status.isSuccess}
                  onClick={() => void run("install", () => install({ environmentId, input: {} }))}
                >
                  {gt`Install`}
                </Button>
              </SetupStep>
              <SetupStep
                title={gt`Allow Accessibility and Screen Recording`}
                detail={
                  installed && !allowed
                    ? gt`Opens a guide on ${{ machine: environment.label }} through both switches in System Settings.`
                    : null
                }
                done={allowed}
                doneLabel={gt({ context: "permission status" })`Allowed`}
              >
                <Button
                  size="xs"
                  variant="outline"
                  disabled={!canAllow || running !== null || !installed}
                  onClick={() => void run("allow", () => allow({ environmentId, input: {} }))}
                >
                  <T context="verb, grant a permission">Allow</T>
                </Button>
              </SetupStep>
              <SetupStep
                title={gt`Check it works`}
                detail={gt`Reads the screen and types in a test TextEdit window in the background.`}
                done={worked}
                doneLabel={gt({ context: "check result" })`Works`}
              >
                <Button
                  size="xs"
                  variant="outline"
                  disabled={running !== null || !allowed}
                  onClick={() =>
                    void run("check", () => runCheck({ environmentId, input: {} })).then(setWorked)
                  }
                >
                  <T context="verb, runs a test">Check</T>
                </Button>
              </SetupStep>
              {error ? (
                <p role="status" className="flex items-start gap-2 text-xs text-muted-foreground">
                  <AlertTriangleIcon
                    className="mt-0.5 size-3.5 shrink-0 text-warning"
                    aria-hidden="true"
                  />
                  {error}
                </p>
              ) : null}
            </div>
          )}
        </DialogPanel>
        <DialogFooter>
          <Button onClick={onClose}>
            <T>Done</T>
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}

const AUTOMATIC = "automatic";

/** One setup step: done, or what the user does next. */
function SetupStep({
  title,
  detail,
  done,
  doneLabel,
  children,
}: {
  readonly title: string;
  readonly detail?: ReactNode;
  readonly done: boolean;
  readonly doneLabel: string;
  readonly children?: ReactNode;
}) {
  return (
    <div className="flex items-center gap-3 rounded-lg border px-3 py-2">
      <div className="min-w-0 flex-1">
        <p className="font-medium">{title}</p>
        {detail ? <div className="text-xs text-muted-foreground">{detail}</div> : null}
      </div>
      {done ? (
        <span role="status" className="flex shrink-0 items-center gap-1 text-xs text-success">
          <CircleCheckIcon className="size-4" aria-hidden="true" />
          {doneLabel}
        </span>
      ) : (
        <div className="flex shrink-0 items-center gap-2">{children}</div>
      )}
    </div>
  );
}

export function BrowserUseSetupDialog({
  environments,
  onClose,
}: {
  readonly environments: ReadonlyArray<SetupEnvironment>;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const [environmentId, setEnvironmentId] = useState(environments[0]!.environmentId);
  const environment =
    environments.find((candidate) => candidate.environmentId === environmentId) ?? environments[0]!;
  // The browser and its connection are per machine, so this writes only the chosen one.
  const saved = useServerConfigs().get(environmentId)?.settings;
  const updateSettings = useAtomCommand(serverEnvironment.updateSettings, { reportFailure: false });
  const status = useEnvironmentQuery(
    previewEnvironment.browserUseStatus({ environmentId, input: {} }),
  );
  const openDebugging = useAtomCommand(previewEnvironment.browserUseOpenDebugging, {
    reportFailure: false,
  });
  const runCheck = useAtomCommand(previewEnvironment.browserUseCheck, { reportFailure: false });
  const { copyToClipboard, isCopied } = useCopyToClipboard();
  const [checking, setChecking] = useState(false);
  const [worked, setWorked] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const browsers = status.data?.browsers ?? [];
  const browser = browsers.find((candidate) => candidate.id === status.data?.active);
  const name = browser?.name ?? gt`your browser`;
  const connection = status.data?.connection ?? "idle";
  const allowed = connection === "connected" || worked;
  const none = status.isSuccess && browsers.length === 0;

  /** Null when a step above already shows what went wrong. */
  const failureMessage = (result: AtomCommandResult<unknown, unknown>) => {
    if (result._tag === "Success" || isAtomCommandInterrupted(result)) return null;
    const cause = squashAtomCommandFailure(result);
    if (!isBrowserUseError(cause)) return gt`Could not reach ${{ machine: environment.label }}.`;
    switch (cause.reason) {
      case "waitingForAllow":
        return gt`Click Allow in ${{ browser: name }}, then check again.`;
      case "declined":
      case "notRunning":
      case "debuggingOff":
      case "noBrowser":
        return null;
      default:
        return cause.detail;
    }
  };

  const turnOn = async () => {
    if (!browser) return;
    setError(null);
    const result = await openDebugging({ environmentId, input: { browser: browser.id } });
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setError(gt`Could not open it. Copy the link and open it in ${{ browser: name }}.`);
    }
  };

  const check = async () => {
    setError(null);
    setChecking(true);
    const result = await runCheck({ environmentId, input: {} });
    setChecking(false);
    setWorked(result._tag === "Success");
    setError(failureMessage(result));
    status.refresh();
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Set up Browser Use</T>
          </DialogTitle>
          <DialogDescription>
            {gt`Agents work in your own browser on ${{ machine: environment.label }}. They open their own tabs in the background and leave yours alone.`}
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <EnvironmentPicker
            environments={environments}
            value={environmentId}
            onChange={setEnvironmentId}
          />
          {none ? (
            <p className="flex items-start gap-2 text-xs text-muted-foreground">
              <AlertTriangleIcon
                className="mt-0.5 size-3.5 shrink-0 text-warning"
                aria-hidden="true"
              />
              {gt`No Chrome, Edge, Brave, Vivaldi or Chromium was found on ${{ machine: environment.label }}. Install one, then reopen this.`}
            </p>
          ) : (
            <div className="space-y-2">
              {browsers.length > 1 ? (
                <div className="flex items-center gap-3 rounded-lg border px-3 py-2">
                  <p className="min-w-0 flex-1 font-medium">
                    <T>Browser</T>
                  </p>
                  <Select
                    value={saved?.browserUseBrowser ?? AUTOMATIC}
                    onValueChange={(value) => {
                      const chosen = browsers.find((candidate) => candidate.id === value);
                      void updateSettings({
                        environmentId,
                        input: { patch: { browserUseBrowser: chosen?.id ?? null } },
                      });
                    }}
                  >
                    <SelectTrigger size="sm" className="w-44 min-w-0" aria-label={gt`Browser`}>
                      <SelectValue>
                        {saved?.browserUseBrowser
                          ? browsers.find((candidate) => candidate.id === saved.browserUseBrowser)
                              ?.name
                          : gt({ context: "browser choice" })`Automatic`}
                      </SelectValue>
                    </SelectTrigger>
                    <SelectPopup align="end" alignItemWithTrigger={false}>
                      <SelectItem value={AUTOMATIC}>
                        {gt({ context: "browser choice" })`Automatic`}
                      </SelectItem>
                      {browsers.map((candidate) => (
                        <SelectItem key={candidate.id} value={candidate.id}>
                          {candidate.name}
                        </SelectItem>
                      ))}
                    </SelectPopup>
                  </Select>
                </div>
              ) : null}
              <SetupStep
                title={gt`Open ${{ browser: name }}`}
                done={browser?.running === true}
                doneLabel={gt({ context: "browser state" })`Open`}
              />
              <SetupStep
                title={gt`Turn on remote debugging`}
                detail={
                  browser && !browser.debugging ? (
                    <T>
                      Open{" "}
                      <Var>
                        <code>{browser.debuggingUrl}</code>
                      </Var>
                      , then turn on Allow remote debugging.
                    </T>
                  ) : null
                }
                done={browser?.debugging === true}
                doneLabel={gt({ context: "remote debugging state" })`On`}
              >
                <Button
                  size="xs"
                  variant="outline"
                  aria-label={gt`Copy link`}
                  disabled={!browser}
                  onClick={() => browser && copyToClipboard(browser.debuggingUrl, undefined)}
                >
                  {isCopied ? <T context="clipboard state">Copied</T> : <T context="verb">Copy</T>}
                </Button>
                <Button
                  size="xs"
                  variant="outline"
                  disabled={!browser?.running}
                  onClick={() => void turnOn()}
                >
                  <T context="verb, opens a settings page">Turn on</T>
                </Button>
              </SetupStep>
              <SetupStep
                title={gt`Click Allow when ${{ browser: name }} asks`}
                detail={
                  connection === "waiting"
                    ? gt`${{ browser: name }} is asking now.`
                    : connection === "declined"
                      ? gt`It was cancelled. Check again and click Allow.`
                      : null
                }
                done={allowed}
                doneLabel={gt({ context: "permission status" })`Allowed`}
              />
              <SetupStep
                title={gt`Check it works`}
                detail={gt`Opens a tab in the background, reads it and closes it.`}
                done={worked}
                doneLabel={gt({ context: "check result" })`Works`}
              >
                <Button
                  size="xs"
                  variant="outline"
                  disabled={checking || browser?.debugging !== true}
                  onClick={() => void check()}
                >
                  <T context="verb, runs a test">Check</T>
                </Button>
              </SetupStep>
              {error ? (
                <p role="status" className="flex items-start gap-2 text-xs text-muted-foreground">
                  <AlertTriangleIcon
                    className="mt-0.5 size-3.5 shrink-0 text-warning"
                    aria-hidden="true"
                  />
                  {error}
                </p>
              ) : null}
            </div>
          )}
        </DialogPanel>
        <DialogFooter>
          <Button onClick={onClose}>
            <T>Done</T>
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}
