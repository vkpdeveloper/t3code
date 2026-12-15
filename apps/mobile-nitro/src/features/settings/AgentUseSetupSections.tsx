import { useAtomValue } from "@effect/atom-react";
import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  type BrowserUseBrowserId,
  CUA_DRIVER_INSTALL_COMMAND,
  type EnvironmentId,
  isBrowserUseError,
  isComputerUseError,
} from "@t3tools/contracts";
import { AsyncResult, type Atom } from "effect/reactivity";
import { msg } from "gt-i18n";
import { useState } from "react";
import { View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { copyText } from "../../platform/native.ts";
import { formatQueryError } from "../../state/forge.ts";
import { useOptionalAtomValue } from "../../state/optionalAtom.ts";
import { previewEnvironment } from "../../state/preview.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { ChoiceRow } from "./controls.tsx";

/** apps/mobile's useEnvironmentQuery: an optional query with its error text. */
function useQuery<A, E>(atom: Atom.Atom<AsyncResult.AsyncResult<A, E>> | null) {
  const m = useMessages();
  const result = useOptionalAtomValue(atom);
  return {
    data: result === null ? null : AsyncResult.getOrElse(result, () => null),
    error: result?._tag === "Failure" ? formatQueryError(result.cause, m) : null,
    isPending: result?.waiting === true,
    refresh: () => {
      if (atom !== null) appAtomRegistry.refresh(atom);
    },
  };
}

/** The browser and its connection live on the machine that runs agents, so this sets up one. */
export function BrowserUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
  /** Null picks the first browser with remote debugging on. */
  readonly saved: BrowserUseBrowserId | null;
  readonly disabled: boolean;
  readonly managed: string | undefined;
  readonly onChange: (browser: BrowserUseBrowserId | null) => void;
}) {
  const m = useMessages();
  const status = useQuery(
    previewEnvironment.browserUseStatus({ environmentId: props.environmentId, input: {} }),
  );
  const [checking, setChecking] = useState(false);
  const [worked, setWorked] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const browsers = status.data?.browsers ?? [];
  const browser = browsers.find((candidate) => candidate.id === status.data?.active);
  const name = browser?.name ?? m(msg("your browser"));
  const connection = status.data?.connection ?? "idle";
  const none = status.data !== null && browsers.length === 0;

  const turnOn = async () => {
    if (!browser) return;
    setError(null);
    const result = await runAtomCommand(
      appAtomRegistry,
      previewEnvironment.browserUseOpenDebugging,
      { environmentId: props.environmentId, input: { browser: browser.id } },
      { reportFailure: false },
    );
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setError(m(msg`Could not open it. Copy the link and open it in ${{ browser: name }}.`));
    }
  };

  const check = async () => {
    setError(null);
    setChecking(true);
    const result = await runAtomCommand(
      appAtomRegistry,
      previewEnvironment.browserUseCheck,
      { environmentId: props.environmentId, input: {} },
      { reportFailure: false },
    );
    setChecking(false);
    setWorked(result._tag === "Success");
    status.refresh();
    if (result._tag === "Success" || isAtomCommandInterrupted(result)) return;
    const cause = squashAtomCommandFailure(result);
    if (!isBrowserUseError(cause)) {
      setError(m(msg`Could not reach ${{ machine: props.machine }}.`));
    } else if (cause.reason === "waitingForAllow") {
      setError(m(msg`Click Allow in ${{ browser: name }}, then check again.`));
    } else if (!["declined", "notRunning", "debuggingOff", "noBrowser"].includes(cause.reason)) {
      setError(cause.detail);
    }
  };

  const note = none
    ? m(
        msg`No Chrome, Edge, Brave, Vivaldi or Chromium was found on ${{ machine: props.machine }}. Install one, then check again.`,
      )
    : (error ??
      status.error ??
      m(msg`Turn on opens the page in ${{ browser: name }} on ${{ machine: props.machine }}.`));
  const footer =
    props.managed === undefined ? note : m(msg`${{ subtitle: note }} ${{ reason: props.managed }}`);
  const step = (done: boolean, doneLabel: string) => (done ? { detail: doneLabel } : {});

  return (
    <GroupedSection title={m(msg("Browser Use setup"))} footer={footer}>
      <GroupedRow
        title={m(msg`Open ${{ browser: name }}`)}
        {...step(browser?.running === true, m(msg({ context: "browser state" })`Open`))}
      />
      <GroupedRow
        title={m(msg("Turn on remote debugging"))}
        {...(browser && !browser.debugging
          ? {
              subtitle: m(
                msg`Open ${{ url: browser.debuggingUrl }}, then turn on Allow remote debugging.`,
              ),
            }
          : {})}
        {...step(browser?.debugging === true, m(msg({ context: "remote debugging state" })`On`))}
        accessory={
          browser?.debugging === true ? undefined : (
            <View layout={{ flexDirection: "row", gap: 8 }}>
              <Button
                label={m(msg({ context: "verb" })`Copy`)}
                tone="secondary"
                compact
                disabled={!browser}
                onPress={() => browser && copyText(browser.debuggingUrl)}
              />
              <Button
                label={m(msg({ context: "verb, opens a settings page" })`Turn on`)}
                compact
                disabled={!browser?.running}
                onPress={() => void turnOn()}
              />
            </View>
          )
        }
      />
      <GroupedRow
        title={m(msg`Click Allow when ${{ browser: name }} asks`)}
        {...(connection === "waiting"
          ? { subtitle: m(msg`${{ browser: name }} is asking now.`) }
          : connection === "declined"
            ? { subtitle: m(msg("It was cancelled. Check again and click Allow.")) }
            : {})}
        {...step(
          connection === "connected" || worked,
          m(msg({ context: "permission status" })`Allowed`),
        )}
      />
      <GroupedRow
        title={m(msg("Check it works"))}
        subtitle={m(msg("Opens a tab in the background, reads it and closes it."))}
        {...step(worked, m(msg({ context: "check result" })`Works`))}
        accessory={
          worked ? undefined : (
            <Button
              label={m(msg({ context: "verb, runs a test" })`Check`)}
              compact
              disabled={checking || browser?.debugging !== true}
              onPress={() => void check()}
            />
          )
        }
      />
      {browsers.length > 1 ? (
        <>
          <ChoiceRow
            title={m(msg({ context: "browser choice" })`Automatic`)}
            selected={props.saved === null}
            disabled={props.disabled}
            onPress={() => props.onChange(null)}
          />
          {browsers.map((candidate) => (
            <ChoiceRow
              key={candidate.id}
              title={candidate.name}
              selected={props.saved === candidate.id}
              disabled={props.disabled}
              onPress={() => props.onChange(candidate.id)}
            />
          ))}
        </>
      ) : null}
    </GroupedSection>
  );
}

/** Computer Use runs on Cua Driver; the steps follow its install and grants while shown. */
export function ComputerUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
}) {
  const m = useMessages();
  const canInstall = useAtomValue(
    previewEnvironment.computerUseInstall.permissionAtom(props.environmentId),
  );
  const canAllow = useAtomValue(
    previewEnvironment.computerUseAllow.permissionAtom(props.environmentId),
  );
  const status = useQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId: props.environmentId, input: {} }),
  );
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
          : m(msg`Could not reach ${{ machine: props.machine }}.`),
      );
    }
    return false;
  };
  const input = { environmentId: props.environmentId, input: {} };
  const step = (done: boolean, doneLabel: string) => (done ? { detail: doneLabel } : {});

  const footer =
    error ??
    status.error ??
    (outdated
      ? m(msg`Update T3 Code on ${{ machine: props.machine }} to set up Computer Use.`)
      : m(
          msg`Agents use the apps on ${{ machine: props.machine }} through Cua Driver, a free, open source app. It works in the background, even with apps on other Spaces.`,
        ));

  return (
    <GroupedSection title={m(msg("Computer Use setup"))} footer={footer}>
      <GroupedRow
        title={m(msg("Install Cua Driver"))}
        {...(installed
          ? {}
          : {
              subtitle:
                running === "install"
                  ? m(msg("Installing. This can take a minute."))
                  : m(msg("Or copy the command to run it in Terminal.")),
            })}
        {...step(installed, m(msg("Installed")))}
        accessory={
          installed ? undefined : (
            <View layout={{ flexDirection: "row", gap: 8 }}>
              <Button
                label={m(msg({ context: "verb" })`Copy`)}
                tone="secondary"
                compact
                onPress={() => copyText(CUA_DRIVER_INSTALL_COMMAND)}
              />
              <Button
                label={m(msg({ context: "verb" })`Install`)}
                compact
                disabled={!canInstall || running !== null || outdated || status.data === null}
                onPress={() =>
                  void run("install", () =>
                    runAtomCommand(appAtomRegistry, previewEnvironment.computerUseInstall, input, {
                      reportFailure: false,
                    }),
                  )
                }
              />
            </View>
          )
        }
      />
      <GroupedRow
        title={m(msg("Allow Accessibility and Screen Recording"))}
        {...(installed && !allowed
          ? {
              subtitle: m(
                msg`Opens a guide on ${{ machine: props.machine }} through both switches in System Settings.`,
              ),
            }
          : {})}
        {...step(allowed, m(msg({ context: "permission status" })`Allowed`))}
        accessory={
          allowed ? undefined : (
            <Button
              label={m(msg({ context: "verb, grant a permission" })`Allow`)}
              compact
              disabled={!canAllow || running !== null || !installed}
              onPress={() =>
                void run("allow", () =>
                  runAtomCommand(appAtomRegistry, previewEnvironment.computerUseAllow, input, {
                    reportFailure: false,
                  }),
                )
              }
            />
          )
        }
      />
      <GroupedRow
        title={m(msg("Check it works"))}
        subtitle={m(msg("Reads the screen and types in a test TextEdit window in the background."))}
        {...step(worked, m(msg({ context: "check result" })`Works`))}
        accessory={
          worked ? undefined : (
            <Button
              label={m(msg({ context: "verb, runs a test" })`Check`)}
              compact
              disabled={running !== null || !allowed}
              onPress={() =>
                void run("check", () =>
                  runAtomCommand(appAtomRegistry, previewEnvironment.computerUseCheck, input, {
                    reportFailure: false,
                  }),
                ).then(setWorked)
              }
            />
          )
        }
      />
    </GroupedSection>
  );
}
