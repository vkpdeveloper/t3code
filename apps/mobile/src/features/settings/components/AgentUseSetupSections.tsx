import { useAtomValue } from "@effect/atom-react";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  type BrowserUseBrowserId,
  type ComputerUsePermission,
  type EnvironmentId,
  isBrowserUseError,
} from "@t3tools/contracts";
import * as Clipboard from "expo-clipboard";
import { useGT } from "gt-react-native";
import { type ReactNode, useState } from "react";
import { View } from "react-native";

import { Button } from "../../../components/ui/Button";
import { ListChoiceRow } from "../../../components/ui/ListChoiceRow";
import { ListRowLayout } from "../../../components/ui/ListRowLayout";
import { notifyClipboardWriteStart } from "../../../lib/clipboardWriteObserver";
import { cn } from "../../../lib/cn";
import { previewEnvironment } from "../../../state/preview";
import { useEnvironmentQuery } from "../../../state/query";
import { useAtomCommand } from "../../../state/use-atom-command";
import { SettingsSection } from "./SettingsSection";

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
  const gt = useGT();
  const status = useEnvironmentQuery(
    previewEnvironment.browserUseStatus({ environmentId: props.environmentId, input: {} }),
  );
  const openDebugging = useAtomCommand(previewEnvironment.browserUseOpenDebugging, {
    reportFailure: false,
  });
  const runCheck = useAtomCommand(previewEnvironment.browserUseCheck, { reportFailure: false });
  const [checking, setChecking] = useState(false);
  const [worked, setWorked] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const browsers = status.data?.browsers ?? [];
  const browser = browsers.find((candidate) => candidate.id === status.data?.active);
  const name = browser?.name ?? gt`your browser`;
  const connection = status.data?.connection ?? "idle";
  const none = status.data !== null && browsers.length === 0;

  const turnOn = async () => {
    if (!browser) return;
    setError(null);
    const result = await openDebugging({
      environmentId: props.environmentId,
      input: { browser: browser.id },
    });
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setError(gt`Could not open it. Copy the link and open it in ${{ browser: name }}.`);
    }
  };

  const check = async () => {
    setError(null);
    setChecking(true);
    const result = await runCheck({ environmentId: props.environmentId, input: {} });
    setChecking(false);
    setWorked(result._tag === "Success");
    status.refresh();
    if (result._tag === "Success" || isAtomCommandInterrupted(result)) return;
    const cause = squashAtomCommandFailure(result);
    if (!isBrowserUseError(cause)) {
      setError(gt`Could not reach ${{ machine: props.machine }}.`);
    } else if (cause.reason === "waitingForAllow") {
      setError(gt`Click Allow in ${{ browser: name }}, then check again.`);
    } else if (!["declined", "notRunning", "debuggingOff", "noBrowser"].includes(cause.reason)) {
      setError(cause.detail);
    }
  };

  const note = none
    ? gt`No Chrome, Edge, Brave, Vivaldi or Chromium was found on ${{ machine: props.machine }}. Install one, then check again.`
    : (error ??
      status.error ??
      gt`Turn on opens the page in ${{ browser: name }} on ${{ machine: props.machine }}.`);
  const footer =
    props.managed === undefined ? note : gt`${{ subtitle: note }} ${{ reason: props.managed }}`;

  return (
    <SettingsSection title={gt`Browser Use setup`} footer={footer}>
      <StepRow
        label={gt`Open ${{ browser: name }}`}
        done={browser?.running === true}
        doneLabel={gt({ context: "browser state" })`Open`}
      />
      <StepRow
        label={gt`Turn on remote debugging`}
        description={
          browser && !browser.debugging
            ? gt`Open ${{ url: browser.debuggingUrl }}, then turn on Allow remote debugging.`
            : undefined
        }
        done={browser?.debugging === true}
        doneLabel={gt({ context: "remote debugging state" })`On`}
        separated
        accessory={
          <View className="flex-row gap-2">
            <Button
              label={gt({ context: "verb" })`Copy`}
              accessibilityLabel={gt`Copy link`}
              size="compact"
              tone="secondary"
              disabled={!browser}
              onPress={() => {
                if (!browser) return;
                notifyClipboardWriteStart();
                void Clipboard.setStringAsync(browser.debuggingUrl);
              }}
            />
            <Button
              label={gt({ context: "verb, opens a settings page" })`Turn on`}
              size="compact"
              disabled={!browser?.running}
              onPress={() => void turnOn()}
            />
          </View>
        }
      />
      <StepRow
        label={gt`Click Allow when ${{ browser: name }} asks`}
        description={
          connection === "waiting"
            ? gt`${{ browser: name }} is asking now.`
            : connection === "declined"
              ? gt`It was cancelled. Check again and click Allow.`
              : undefined
        }
        done={connection === "connected" || worked}
        doneLabel={gt({ context: "permission status" })`Allowed`}
        separated
      />
      <StepRow
        label={gt`Check it works`}
        description={gt`Opens a tab in the background, reads it and closes it.`}
        done={worked}
        doneLabel={gt({ context: "check result" })`Works`}
        separated
        accessory={
          <Button
            label={gt({ context: "verb, runs a test" })`Check`}
            size="compact"
            loading={checking}
            disabled={checking || browser?.debugging !== true}
            onPress={() => void check()}
          />
        }
      />
      {browsers.length > 1 ? (
        <>
          <ListChoiceRow
            label={gt({ context: "browser choice" })`Automatic`}
            selected={props.saved === null}
            separated
            disabled={props.disabled}
            onPress={() => props.onChange(null)}
          />
          {browsers.map((candidate) => (
            <ListChoiceRow
              key={candidate.id}
              label={candidate.name}
              selected={props.saved === candidate.id}
              separated
              disabled={props.disabled}
              onPress={() => props.onChange(candidate.id)}
            />
          ))}
        </>
      ) : null}
    </SettingsSection>
  );
}

/** One step of Browser Use setup: what it shows once done, else what to do next. */
function StepRow(props: {
  readonly label: string;
  readonly description?: string | undefined;
  readonly done: boolean;
  readonly doneLabel: string;
  readonly separated?: boolean;
  readonly accessory?: ReactNode;
}) {
  return (
    <View className={cn("bg-grouped-card", props.separated && "border-t border-border-subtle")}>
      <ListRowLayout
        label={props.label}
        {...(props.description === undefined ? {} : { description: props.description })}
        {...(props.done ? { detail: props.doneLabel } : {})}
        accessory={props.done ? undefined : props.accessory}
      />
    </View>
  );
}

/** Computer Use needs two Mac permissions; the rows follow System Settings while shown. */
export function ComputerUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
}) {
  const gt = useGT();
  const canOpenSettings = useAtomValue(
    previewEnvironment.computerUseOpenSettings.permissionAtom(props.environmentId),
  );
  const status = useEnvironmentQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId: props.environmentId, input: {} }),
  );
  const openSettings = useAtomCommand(previewEnvironment.computerUseOpenSettings, {
    reportFailure: false,
  });
  const [askedScreenRecording, setAskedScreenRecording] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const accessibility = status.data?.accessibility === true;
  const screenRecording = status.data?.screenRecording === true;
  const unreadable =
    status.data !== null &&
    (status.data.accessibility === null || status.data.screenRecording === null);
  const opensNote = gt`Opens System Settings on ${{ machine: props.machine }}.`;

  const allow = async (permission: ComputerUsePermission) => {
    setError(null);
    if (permission === "screen-recording") setAskedScreenRecording(true);
    const result = await openSettings({
      environmentId: props.environmentId,
      input: { permission },
    });
    if (result._tag === "Failure")
      setError(gt`Could not open System Settings on ${{ machine: props.machine }}.`);
  };

  const ready = accessibility && screenRecording;
  const progress = ready
    ? gt`Computer Use is ready.`
    : unreadable
      ? gt`Could not read the permissions on ${{ machine: props.machine }}. Update T3 Code there and try again.`
      : askedScreenRecording && !screenRecording
        ? gt`Turned on Screen Recording? Restart T3 Code on ${{ machine: props.machine }} to finish.`
        : opensNote;
  // A server started from a terminal or by launchd gets these under that app, not T3 Code.
  const otherApp =
    status.data?.responsibleApp?.isT3Code === false ? status.data.responsibleApp : null;
  const appHint =
    otherApp === null || ready || unreadable
      ? undefined
      : gt`In System Settings, turn on ${{ app: otherApp.name }} in both lists, or add it with +.`;
  const footer =
    error ??
    status.error ??
    (appHint === undefined ? progress : gt`${{ subtitle: progress }} ${{ reason: appHint }}`);
  const permissions = [
    {
      id: "accessibility",
      label: gt`Accessibility`,
      description: gt`Click, type and read controls in apps.`,
      granted: accessibility,
    },
    {
      id: "screen-recording",
      label: gt`Screen Recording`,
      description: gt`See app windows.`,
      granted: screenRecording,
    },
  ] as const;

  return (
    <SettingsSection title={gt`Mac permissions`} footer={footer}>
      {permissions.map((permission, index) => (
        <SetupRow
          key={permission.id}
          label={permission.label}
          description={permission.description}
          granted={permission.granted}
          separated={index > 0}
          disabled={!canOpenSettings || status.data === null}
          hint={opensNote}
          onAllow={() => void allow(permission.id)}
        />
      ))}
    </SettingsSection>
  );
}

/** One thing setup needs: "Allowed" once it is in place, otherwise a button to get it. */
function SetupRow(props: {
  readonly label: string;
  readonly description: string;
  readonly granted: boolean;
  readonly separated?: boolean;
  readonly disabled: boolean;
  readonly hint?: string;
  readonly onAllow: () => void;
}) {
  const gt = useGT();
  return (
    <View className={cn("bg-grouped-card", props.separated && "border-t border-border-subtle")}>
      <ListRowLayout
        label={props.label}
        description={props.description}
        detail={props.granted ? gt({ context: "permission status" })`Allowed` : undefined}
        accessory={
          props.granted ? undefined : (
            <Button
              label={gt({ context: "verb, grant a permission" })`Allow`}
              accessibilityLabel={gt`Allow ${{ permission: props.label }}`}
              accessibilityHint={props.hint}
              size="compact"
              disabled={props.disabled}
              onPress={props.onAllow}
            />
          )
        }
      />
    </View>
  );
}
