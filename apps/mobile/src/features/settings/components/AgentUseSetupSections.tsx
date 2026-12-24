import { useAtomValue } from "@effect/atom-react";
import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { type BrowserUseBrowserId, isBrowserUseError } from "@t3tools/contracts/browserUse";
import { CUA_DRIVER_INSTALL_COMMAND, isComputerUseError } from "@t3tools/contracts/computerUse";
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
  /** Null picks the first browser with the extension connected. */
  readonly saved: BrowserUseBrowserId | null;
  readonly disabled: boolean;
  readonly managed: string | undefined;
  readonly onChange: (browser: BrowserUseBrowserId | null) => void;
}) {
  const gt = useGT();
  const status = useEnvironmentQuery(
    previewEnvironment.browserUseStatus({ environmentId: props.environmentId, input: {} }),
  );
  const openExtensions = useAtomCommand(previewEnvironment.browserUseOpenExtensions, {
    reportFailure: false,
  });
  const runCheck = useAtomCommand(previewEnvironment.browserUseCheck, { reportFailure: false });
  const [checking, setChecking] = useState(false);
  const [worked, setWorked] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const browsers = status.data?.browsers ?? [];
  const browser = browsers.find((candidate) => candidate.id === status.data?.active);
  const name = browser?.name ?? gt`your browser`;
  const folder = status.data?.extensionFolder;
  const none = status.data !== null && browsers.length === 0;

  const openPage = async () => {
    if (!browser) return;
    setError(null);
    const result = await openExtensions({
      environmentId: props.environmentId,
      input: { browser: browser.id },
    });
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      setError(
        gt`Could not open it. Open ${{ url: browser.extensionsUrl }} in ${{ browser: name }}.`,
      );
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
    } else if (!["notRunning", "noExtension", "noBrowser"].includes(cause.reason)) {
      setError(cause.detail);
    }
  };

  const note = none
    ? gt`No Chrome, Edge, Brave, Vivaldi or Chromium was found on ${{ machine: props.machine }}. Install one, then check again.`
    : (error ??
      status.error ??
      gt`Open shows the extensions page in ${{ browser: name }} on ${{ machine: props.machine }}.`);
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
        label={gt`Install the T3 Code extension`}
        description={
          browser && !browser.extension && folder
            ? gt`In ${{ url: browser.extensionsUrl }}, turn on Developer mode, click Load unpacked and choose ${{ folder }}.`
            : undefined
        }
        done={browser?.extension === true}
        doneLabel={gt({ context: "extension state" })`Installed`}
        separated
        accessory={
          <View className="flex-row gap-2">
            <Button
              label={gt({ context: "verb" })`Copy`}
              accessibilityLabel={gt`Copy folder path`}
              size="compact"
              tone="secondary"
              disabled={!folder}
              onPress={() => {
                if (!folder) return;
                notifyClipboardWriteStart();
                void Clipboard.setStringAsync(folder);
              }}
            />
            <Button
              label={gt({ context: "verb, opens a settings page" })`Open`}
              size="compact"
              disabled={!browser?.running}
              onPress={() => void openPage()}
            />
          </View>
        }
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
            disabled={checking || browser?.extension !== true}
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

/** One setup step: what it shows once done, else what to do next. */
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

/** Computer Use runs on Cua Driver; the steps follow its install and grants while shown. */
export function ComputerUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
}) {
  const gt = useGT();
  const canInstall = useAtomValue(
    previewEnvironment.computerUseInstall.permissionAtom(props.environmentId),
  );
  const canAllow = useAtomValue(
    previewEnvironment.computerUseAllow.permissionAtom(props.environmentId),
  );
  const status = useEnvironmentQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId: props.environmentId, input: {} }),
  );
  const install = useAtomCommand(previewEnvironment.computerUseInstall, { reportFailure: false });
  const allow = useAtomCommand(previewEnvironment.computerUseAllow, { reportFailure: false });
  const runCheck = useAtomCommand(previewEnvironment.computerUseCheck, { reportFailure: false });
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
          : gt`Could not reach ${{ machine: props.machine }}.`,
      );
    }
    return false;
  };

  const footer =
    error ??
    status.error ??
    (outdated
      ? gt`Update T3 Code on ${{ machine: props.machine }} to set up Computer Use.`
      : gt`Agents use the apps on ${{ machine: props.machine }} through Cua Driver, a free, open source app. It works in the background, even with apps on other Spaces.`);

  return (
    <SettingsSection title={gt`Computer Use setup`} footer={footer}>
      <StepRow
        label={gt`Install Cua Driver`}
        description={
          installed
            ? undefined
            : running === "install"
              ? gt`Installing. This can take a minute.`
              : gt`Or copy the command to run it in Terminal.`
        }
        done={installed}
        doneLabel={gt`Installed`}
        accessory={
          <View className="flex-row gap-2">
            <Button
              label={gt({ context: "verb" })`Copy`}
              accessibilityLabel={gt`Copy install command`}
              size="compact"
              tone="secondary"
              onPress={() => {
                notifyClipboardWriteStart();
                void Clipboard.setStringAsync(CUA_DRIVER_INSTALL_COMMAND);
              }}
            />
            <Button
              label={gt({ context: "verb" })`Install`}
              size="compact"
              loading={running === "install"}
              disabled={!canInstall || running !== null || outdated || status.data === null}
              onPress={() =>
                void run("install", () =>
                  install({ environmentId: props.environmentId, input: {} }),
                )
              }
            />
          </View>
        }
      />
      <StepRow
        label={gt`Allow Accessibility and Screen Recording`}
        description={
          installed && !allowed
            ? gt`Opens a guide on ${{ machine: props.machine }} through both switches in System Settings.`
            : undefined
        }
        done={allowed}
        doneLabel={gt({ context: "permission status" })`Allowed`}
        separated
        accessory={
          <Button
            label={gt({ context: "verb, grant a permission" })`Allow`}
            size="compact"
            loading={running === "allow"}
            disabled={!canAllow || running !== null || !installed}
            onPress={() =>
              void run("allow", () => allow({ environmentId: props.environmentId, input: {} }))
            }
          />
        }
      />
      <StepRow
        label={gt`Check it works`}
        description={gt`Reads the screen and types in a test TextEdit window in the background.`}
        done={worked}
        doneLabel={gt({ context: "check result" })`Works`}
        separated
        accessory={
          <Button
            label={gt({ context: "verb, runs a test" })`Check`}
            size="compact"
            loading={running === "check"}
            disabled={running !== null || !allowed}
            onPress={() =>
              void run("check", () =>
                runCheck({ environmentId: props.environmentId, input: {} }),
              ).then(setWorked)
            }
          />
        }
      />
    </SettingsSection>
  );
}
