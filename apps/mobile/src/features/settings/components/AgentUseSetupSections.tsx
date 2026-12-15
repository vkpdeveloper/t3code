import { useAtomValue } from "@effect/atom-react";
import {
  type BrowserUseProfileOption,
  type BrowserUseProfileSelection,
  type ComputerUsePermission,
  type EnvironmentId,
  sameBrowserUseProfile,
} from "@t3tools/contracts";
import { part, plural, useGT } from "gt-react-native";
import { useState } from "react";
import { View } from "react-native";

import { Button } from "../../../components/ui/Button";
import { ListActionRow } from "../../../components/ui/ListActionRow";
import { ListChoiceRow } from "../../../components/ui/ListChoiceRow";
import { ListRowLayout } from "../../../components/ui/ListRowLayout";
import { cn } from "../../../lib/cn";
import { previewEnvironment } from "../../../state/preview";
import { useEnvironmentQuery } from "../../../state/query";
import { useAtomCommand } from "../../../state/use-atom-command";
import { SettingsSection } from "./SettingsSection";

const browserUseProfileLabel = (profile: BrowserUseProfileOption) =>
  `${profile.name} (${profile.browserName})`;

/** Profiles live on the machine that runs agents, so this sets up one environment. */
export function BrowserUseSetupSection(props: {
  readonly environmentId: EnvironmentId;
  readonly machine: string;
  /** The profile the server holds; a newly saved one checks again by itself. */
  readonly saved: BrowserUseProfileSelection | null;
  readonly disabled: boolean;
  readonly managed: string | undefined;
  readonly browserAccess: boolean;
  readonly browserAccessDisabled: boolean;
  readonly onChange: (profile: BrowserUseProfileSelection | null) => void;
  readonly onEnableBrowserAccess: () => void;
}) {
  const gt = useGT();
  const listed = useEnvironmentQuery(
    previewEnvironment.browserUseProfiles({ environmentId: props.environmentId, input: {} }),
  );
  const profiles = listed.data?.profiles ?? [];
  const none = listed.data !== null && profiles.length === 0;
  // The check starts the user's browser on the host, so it waits until they ask for it.
  const [requested, setRequested] = useState(false);
  const check = useEnvironmentQuery(
    requested && listed.data !== null && !none
      ? previewEnvironment.browserUseCheck({
          environmentId: props.environmentId,
          input: { profile: props.saved },
        })
      : null,
  );
  const savedOption = profiles.find((profile) => sameBrowserUseProfile(profile, props.saved));
  const lastUsed =
    savedOption === undefined
      ? profiles.find((profile) => sameBrowserUseProfile(profile, listed.data?.active))
      : undefined;

  const describe = () => {
    if (none)
      return gt`No Chrome, Edge, Brave, Chromium or Vivaldi profile was found on ${{ machine: props.machine }}. Install one and sign in there, then check again.`;
    if (listed.error !== null) return listed.error;
    if (!requested) return undefined;
    if (check.error !== null) return check.error;
    if (check.data === null) return gt`Starting your browser to check it works…`;
    const { label, sites } = check.data;
    if (sites === 0)
      return gt`${{ profile: label }} started, but none of its sign-ins came through. Sign in to a site in that profile, or on Linux run T3 Code in your desktop session, then check again.`;
    return gt`${plural(
      { count: sites },
      {
        one: part`Browser Use is ready with ${{ profile: label }}. Sign-ins for ${{ count: sites }} site came through.`,
        other: part`Browser Use is ready with ${{ profile: label }}. Sign-ins for ${{ count: sites }} sites came through.`,
      },
    )}`;
  };
  const status = describe();
  const footer =
    props.managed === undefined || status === undefined
      ? (status ?? props.managed)
      : gt`${{ subtitle: status }} ${{ reason: props.managed }}`;
  const checked = none || listed.error !== null || check.data !== null || check.error !== null;

  return (
    <SettingsSection title={gt`Browser Use profile`} footer={footer}>
      {props.browserAccess ? null : (
        <SetupRow
          label={gt`Agent browser access`}
          description={gt`Browser Use runs in the agent browser.`}
          granted={false}
          disabled={props.browserAccessDisabled}
          onAllow={props.onEnableBrowserAccess}
        />
      )}
      {profiles.length === 0 ? null : (
        <ListChoiceRow
          label={gt({ context: "browser profile choice" })`Last used`}
          description={lastUsed === undefined ? undefined : browserUseProfileLabel(lastUsed)}
          selected={savedOption === undefined}
          separated={!props.browserAccess}
          disabled={props.disabled}
          onPress={() => {
            setRequested(true);
            props.onChange(null);
          }}
        />
      )}
      {profiles.map((profile) => (
        <ListChoiceRow
          key={`${profile.browser}:${profile.profile}`}
          label={profile.email ?? profile.name}
          description={profile.email ? browserUseProfileLabel(profile) : profile.browserName}
          selected={profile === savedOption}
          separated
          disabled={props.disabled}
          onPress={() => {
            setRequested(true);
            props.onChange({ browser: profile.browser, profile: profile.profile });
          }}
        />
      ))}
      {!requested && !none && listed.error === null ? (
        <View
          className={cn(
            (!props.browserAccess || profiles.length > 0) && "border-t border-border-subtle",
          )}
        >
          <ListActionRow
            icon="checkmark.circle"
            label={gt`Check it works`}
            loading={listed.isPending}
            onPress={() => setRequested(true)}
          />
        </View>
      ) : checked ? (
        <View
          className={cn(
            (!props.browserAccess || profiles.length > 0) && "border-t border-border-subtle",
          )}
        >
          <ListActionRow
            icon="arrow.clockwise"
            label={gt`Check again`}
            loading={listed.isPending || check.isPending}
            onPress={none || listed.error !== null ? listed.refresh : check.refresh}
          />
        </View>
      ) : null}
    </SettingsSection>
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
