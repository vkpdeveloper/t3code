import { useAtomValue } from "@effect/atom-react";
import {
  isAtomCommandInterrupted,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  type BrowserUseBrowserId,
  type ComputerUsePermission,
  type EnvironmentId,
  isBrowserUseError,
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

/** Computer Use needs two Mac permissions; the rows follow System Settings while shown. */
export function ComputerUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
}) {
  const m = useMessages();
  const canOpenSettings = useAtomValue(
    previewEnvironment.computerUseOpenSettings.permissionAtom(props.environmentId),
  );
  const status = useQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId: props.environmentId, input: {} }),
  );
  const [askedScreenRecording, setAskedScreenRecording] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const accessibility = status.data?.accessibility === true;
  const screenRecording = status.data?.screenRecording === true;
  const unreadable =
    status.data !== null &&
    (status.data.accessibility === null || status.data.screenRecording === null);

  const allow = async (permission: ComputerUsePermission) => {
    setError(null);
    if (permission === "screen-recording") setAskedScreenRecording(true);
    const result = await runAtomCommand(
      appAtomRegistry,
      previewEnvironment.computerUseOpenSettings,
      { environmentId: props.environmentId, input: { permission } },
      { reportFailure: false },
    );
    if (result._tag === "Failure")
      setError(m(msg`Could not open System Settings on ${{ machine: props.machine }}.`));
  };

  const ready = accessibility && screenRecording;
  const progress = ready
    ? m(msg("Computer Use is ready."))
    : unreadable
      ? m(
          msg`Could not read the permissions on ${{ machine: props.machine }}. Update T3 Code there and try again.`,
        )
      : askedScreenRecording && !screenRecording
        ? m(
            msg`Turned on Screen Recording? Restart T3 Code on ${{ machine: props.machine }} to finish.`,
          )
        : m(msg`Opens System Settings on ${{ machine: props.machine }}.`);
  // A server started from a terminal or by launchd gets these under that app, not T3 Code.
  const otherApp =
    status.data?.responsibleApp?.isT3Code === false ? status.data.responsibleApp : null;
  const appHint =
    otherApp === null || ready || unreadable
      ? undefined
      : m(
          msg`In System Settings, turn on ${{ app: otherApp.name }} in both lists, or add it with +.`,
        );
  const footer =
    error ??
    status.error ??
    (appHint === undefined ? progress : m(msg`${{ subtitle: progress }} ${{ reason: appHint }}`));
  const permissions = [
    {
      id: "accessibility",
      title: m(msg("Accessibility")),
      subtitle: m(msg("Click, type and read controls in apps.")),
      granted: accessibility,
    },
    {
      id: "screen-recording",
      title: m(msg("Screen Recording")),
      subtitle: m(msg("See app windows.")),
      granted: screenRecording,
    },
  ] as const;

  return (
    <GroupedSection title={m(msg("Mac permissions"))} footer={footer}>
      {permissions.map((permission) => (
        <SetupRow
          key={permission.id}
          title={permission.title}
          subtitle={permission.subtitle}
          granted={permission.granted}
          disabled={!canOpenSettings || status.data === null}
          onAllow={() => void allow(permission.id)}
        />
      ))}
    </GroupedSection>
  );
}

/** One thing setup needs: "Allowed" once it is in place, otherwise a button to get it. */
function SetupRow(props: {
  readonly title: string;
  readonly subtitle: string;
  readonly granted: boolean;
  readonly disabled: boolean;
  readonly onAllow: () => void;
}) {
  const m = useMessages();
  return (
    <GroupedRow
      title={props.title}
      subtitle={props.subtitle}
      detail={props.granted ? m(msg({ context: "permission status" })`Allowed`) : undefined}
      accessory={
        props.granted ? undefined : (
          <Button
            label={m(msg({ context: "verb, grant a permission" })`Allow`)}
            compact
            disabled={props.disabled}
            onPress={props.onAllow}
          />
        )
      }
    />
  );
}
