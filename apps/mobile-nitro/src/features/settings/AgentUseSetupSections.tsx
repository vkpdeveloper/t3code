import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import {
  type BrowserUseProfileOption,
  type BrowserUseProfileSelection,
  type ComputerUsePermission,
  type EnvironmentId,
  sameBrowserUseProfile,
} from "@t3tools/contracts";
import { AsyncResult, type Atom } from "effect/reactivity";
import { msg, part, plural } from "gt-i18n";
import { useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import { formatQueryError } from "../../state/forge.ts";
import { useOptionalAtomValue } from "../../state/optionalAtom.ts";
import { previewEnvironment } from "../../state/preview.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { ActionRow, ChoiceRow } from "./controls.tsx";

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
  const m = useMessages();
  const listed = useQuery(
    previewEnvironment.browserUseProfiles({ environmentId: props.environmentId, input: {} }),
  );
  const profiles = listed.data?.profiles ?? [];
  const none = listed.data !== null && profiles.length === 0;
  // The check starts the user's browser on the host, so it waits until they ask for it.
  const [requested, setRequested] = useState(false);
  const check = useQuery(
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
      return m(
        msg`No Chrome, Edge, Brave, Chromium or Vivaldi profile was found on ${{ machine: props.machine }}. Install one and sign in there, then check again.`,
      );
    if (listed.error !== null) return listed.error;
    if (!requested) return undefined;
    if (check.error !== null) return check.error;
    if (check.data === null) return m(msg("Starting your browser to check it works…"));
    const { label, sites } = check.data;
    if (sites === 0)
      return m(
        msg`${{ profile: label }} started, but none of its sign-ins came through. Sign in to a site in that profile, or on Linux run T3 Code in your desktop session, then check again.`,
      );
    return m(
      msg`${plural(
        { count: sites },
        {
          one: part`Browser Use is ready with ${{ profile: label }}. Sign-ins for ${{ count: sites }} site came through.`,
          other: part`Browser Use is ready with ${{ profile: label }}. Sign-ins for ${{ count: sites }} sites came through.`,
        },
      )}`,
    );
  };
  const status = describe();
  const footer =
    props.managed === undefined || status === undefined
      ? (status ?? props.managed)
      : m(msg`${{ subtitle: status }} ${{ reason: props.managed }}`);
  const checked = none || listed.error !== null || check.data !== null || check.error !== null;

  return (
    <GroupedSection title={m(msg("Browser Use profile"))} footer={footer}>
      {props.browserAccess ? null : (
        <SetupRow
          title={m(msg("Agent browser access"))}
          subtitle={m(msg("Browser Use runs in the agent browser."))}
          granted={false}
          disabled={props.browserAccessDisabled}
          onAllow={props.onEnableBrowserAccess}
        />
      )}
      {profiles.length === 0 ? null : (
        <ChoiceRow
          title={m(msg({ context: "browser profile choice" })`Last used`)}
          description={lastUsed === undefined ? undefined : browserUseProfileLabel(lastUsed)}
          selected={savedOption === undefined}
          disabled={props.disabled}
          onPress={() => {
            setRequested(true);
            props.onChange(null);
          }}
        />
      )}
      {profiles.map((profile) => (
        <ChoiceRow
          key={`${profile.browser}:${profile.profile}`}
          title={profile.email ?? profile.name}
          description={profile.email ? browserUseProfileLabel(profile) : profile.browserName}
          selected={profile === savedOption}
          disabled={props.disabled}
          onPress={() => {
            setRequested(true);
            props.onChange({ browser: profile.browser, profile: profile.profile });
          }}
        />
      ))}
      {!requested && !none && listed.error === null ? (
        <ActionRow
          icon="checkmark.circle"
          title={m(msg("Check it works"))}
          busyTitle={m(msg("Checking…"))}
          busy={listed.isPending}
          onPress={() => setRequested(true)}
        />
      ) : checked ? (
        <ActionRow
          icon="arrow.clockwise"
          title={m(msg("Check again"))}
          busyTitle={m(msg("Checking…"))}
          busy={listed.isPending || check.isPending}
          onPress={none || listed.error !== null ? listed.refresh : check.refresh}
        />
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
