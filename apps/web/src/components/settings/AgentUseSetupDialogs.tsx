import {
  type BrowserUseProfileOption,
  type BrowserUseProfileSelection,
  type ComputerUsePermission,
  type EnvironmentId,
  sameBrowserUseProfile,
} from "@t3tools/contracts";
import { part, plural, T, useGT } from "gt-react";
import { useState } from "react";

import { isElectron } from "~/env";
import { AlertTriangleIcon, CircleCheckIcon, GlobeIcon } from "~/lib/icons";
import { readLocalApi } from "~/localApi";
import { useServerConfigs } from "~/state/entities";
import { usePrimaryEnvironmentId } from "~/state/environments";
import { previewEnvironment } from "~/state/preview";
import { useEnvironmentQuery } from "~/state/query";
import { serverEnvironment } from "~/state/server";
import { useAtomCommand } from "~/state/use-atom-command";
import { MacAccessibilityIcon, MacScreenRecordingIcon } from "../Icons";
import { PermissionChecklist } from "../permissions/PermissionChecklist";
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
  const primaryEnvironmentId = usePrimaryEnvironmentId();
  // The desktop app's own server shares its Mac permissions, so the native helper can guide.
  const local = isElectron && environmentId === primaryEnvironmentId;
  const status = useEnvironmentQuery(
    previewEnvironment.computerUseSetupStatus({ environmentId, input: {} }),
  );
  const openSettings = useAtomCommand(previewEnvironment.computerUseOpenSettings, {
    reportFailure: false,
  });
  const [asked, setAsked] = useState<ReadonlySet<ComputerUsePermission>>(new Set());
  const [error, setError] = useState<string | null>(null);

  const accessibility = status.data?.accessibility === true;
  const screenRecording = status.data?.screenRecording === true;
  const ready = accessibility && screenRecording;
  const unreadable =
    status.data !== null &&
    (status.data.accessibility === null || status.data.screenRecording === null);
  // A server started from a terminal or by launchd gets these under that app, not T3 Code.
  const otherApp =
    status.data?.responsibleApp?.isT3Code === false ? status.data.responsibleApp : null;

  const allow = async (permission: ComputerUsePermission) => {
    setError(null);
    setAsked((previous) => new Set(previous).add(permission));
    const localApi = local ? readLocalApi() : undefined;
    if (localApi) {
      await localApi.shell
        .openSystemSettings(permission)
        .catch(() => setError(gt`Could not open System Settings. Open Privacy & Security there.`));
      return;
    }
    const result = await openSettings({ environmentId, input: { permission } });
    if (result._tag === "Failure")
      setError(gt`Could not open System Settings on ${{ machine: environment.label }}.`);
  };

  const notice = ready
    ? gt`Computer Use is ready.`
    : unreadable
      ? gt`Could not read the permissions on ${{ machine: environment.label }}. Update T3 Code there and try again.`
      : asked.has("screen-recording") && !screenRecording
        ? local
          ? gt`Turned on Screen Recording? Quit and reopen T3 Code to finish.`
          : gt`Turned on Screen Recording? Restart T3 Code on ${{ machine: environment.label }} to finish.`
        : null;

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Set up Computer Use</T>
          </DialogTitle>
          <DialogDescription>
            {local
              ? gt`Allow these so agents can see and use the apps on this Mac.`
              : gt`Allow these on ${{ machine: environment.label }}. Allow opens System Settings there.`}
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <EnvironmentPicker
            environments={environments}
            value={environmentId}
            onChange={setEnvironmentId}
          />
          <PermissionChecklist
            permissions={[
              {
                id: "accessibility",
                icon: <MacAccessibilityIcon className="size-8 shrink-0 drop-shadow-sm" />,
                title: gt`Accessibility`,
                description: gt`Click, type and read controls in apps.`,
                granted: accessibility,
                onAllow: () => void allow("accessibility"),
              },
              {
                id: "screen-recording",
                icon: <MacScreenRecordingIcon className="size-8 shrink-0 drop-shadow-sm" />,
                title: gt`Screen Recording`,
                description: gt`See app windows.`,
                granted: screenRecording,
                onAllow: () => void allow("screen-recording"),
              },
            ]}
          />
          {otherApp !== null && !ready && !unreadable ? (
            <p className="mt-3 text-xs text-muted-foreground">
              {gt`In System Settings, turn on ${{ app: otherApp.name }} in both lists, or add it with +.`}
            </p>
          ) : null}
          {(error ?? notice) ? (
            <p role="status" className="mt-3 text-xs text-muted-foreground">
              {error ?? notice}
            </p>
          ) : null}
        </DialogPanel>
        <DialogFooter>
          <Button variant={ready ? "default" : "outline"} onClick={onClose}>
            {ready ? <T>Done</T> : <T>Later</T>}
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}

const profileKey = (profile: { readonly browser: string; readonly profile: string }) =>
  JSON.stringify([profile.browser, profile.profile]);
const LAST_USED = "last-used";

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
  // Profiles and access are per machine, so this writes only the chosen one.
  const saved = useServerConfigs().get(environmentId)?.settings;
  const updateSettings = useAtomCommand(serverEnvironment.updateSettings, { reportFailure: false });
  const listed = useEnvironmentQuery(
    previewEnvironment.browserUseProfiles({ environmentId, input: {} }),
  );

  const enabled = saved?.enableBrowserUse === true;
  const browserAccess = saved?.enableAgentBrowserAccess !== false;
  const savedProfile = saved?.browserUseProfile ?? null;
  const profiles = listed.data?.profiles ?? [];
  const active = profiles.find((profile) => sameBrowserUseProfile(profile, listed.data?.active));
  const savedOption = profiles.find((profile) => sameBrowserUseProfile(profile, savedProfile));
  const none = listed.isSuccess && profiles.length === 0;
  // Runs once the server holds this profile, and again whenever another one is saved.
  const check = useEnvironmentQuery(
    enabled && !none && listed.data !== null
      ? previewEnvironment.browserUseCheck({ environmentId, input: { profile: savedProfile } })
      : null,
  );
  const label = (profile: BrowserUseProfileOption) => `${profile.name} (${profile.browserName})`;
  const lastUsedLabel = active
    ? gt`Last used: ${{ profile: label(active) }}`
    : gt({ context: "browser profile choice" })`Last used`;

  const write = (patch: {
    readonly enableAgentBrowserAccess?: boolean;
    readonly browserUseProfile?: BrowserUseProfileSelection | null;
  }) => void updateSettings({ environmentId, input: { patch } });

  const warning = (text: string) => (
    <p className="flex items-start gap-2 text-xs text-muted-foreground">
      <AlertTriangleIcon className="mt-0.5 size-3.5 shrink-0 text-warning" aria-hidden="true" />
      {text}
    </p>
  );
  const result = none ? (
    warning(
      gt`No Chrome, Edge, Brave, Chromium or Vivaldi profile was found on ${{ machine: environment.label }}. Install one and sign in there, then reopen this.`,
    )
  ) : check.error !== null ? (
    warning(check.error)
  ) : check.data === null ? (
    enabled ? (
      <p className="text-xs text-muted-foreground">
        <T>Starting your browser to check it works…</T>
      </p>
    ) : null
  ) : check.data.sites === 0 ? (
    warning(
      gt`${{ profile: check.data.label }} started, but none of its sign-ins came through. Sign in to a site in that profile, or on Linux run T3 Code in your desktop session, then check again.`,
    )
  ) : (
    <p className="flex items-start gap-2 text-xs text-muted-foreground">
      <CircleCheckIcon className="mt-0.5 size-3.5 shrink-0 text-success" aria-hidden="true" />
      {gt`${plural(
        { count: check.data.sites },
        {
          one: part`Browser Use is ready with ${{ profile: check.data.label }}. Sign-ins for ${{ count: check.data.sites }} site came through.`,
          other: part`Browser Use is ready with ${{ profile: check.data.label }}. Sign-ins for ${{ count: check.data.sites }} sites came through.`,
        },
      )}`}
    </p>
  );

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogPopup className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <T>Set up Browser Use</T>
          </DialogTitle>
          <DialogDescription>
            {gt`Agents work in a copy of this profile on ${{ machine: environment.label }}, so your own browser is never touched. Saved passwords, history and open tabs stay behind.`}
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <EnvironmentPicker
            environments={environments}
            value={environmentId}
            onChange={setEnvironmentId}
          />
          <div className="space-y-3">
            {browserAccess ? null : (
              <PermissionChecklist
                permissions={[
                  {
                    id: "agent-browser-access",
                    icon: (
                      <GlobeIcon
                        className="size-8 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                    ),
                    title: gt`Agent browser access`,
                    description: gt`Browser Use runs in the agent browser.`,
                    granted: false,
                    onAllow: () => write({ enableAgentBrowserAccess: true }),
                  },
                ]}
              />
            )}
            <div className="flex items-center gap-3 rounded-lg border px-3 py-2">
              <div className="min-w-0 flex-1">
                <p className="font-medium">
                  <T>Profile</T>
                </p>
                <p className="text-xs text-muted-foreground">
                  <T>The signed-in profile agents use.</T>
                </p>
              </div>
              <Select
                value={savedOption ? profileKey(savedOption) : LAST_USED}
                disabled={none || listed.data === null}
                onValueChange={(value) => {
                  const chosen = profiles.find((profile) => profileKey(profile) === value);
                  write({
                    browserUseProfile: chosen
                      ? { browser: chosen.browser, profile: chosen.profile }
                      : null,
                  });
                }}
              >
                <SelectTrigger
                  size="sm"
                  className="w-56 min-w-0"
                  aria-label={gt`Browser Use profile`}
                >
                  <SelectValue>{savedOption ? label(savedOption) : lastUsedLabel}</SelectValue>
                </SelectTrigger>
                <SelectPopup align="end" alignItemWithTrigger={false}>
                  <SelectItem value={LAST_USED}>{lastUsedLabel}</SelectItem>
                  {profiles.map((profile) => (
                    <SelectItem key={profileKey(profile)} value={profileKey(profile)}>
                      <span className="flex w-full min-w-0 items-center justify-between gap-5">
                        <span className="truncate">{profile.email ?? profile.name}</span>
                        <span className="shrink-0 text-xs text-muted-foreground">
                          {profile.email ? label(profile) : profile.browserName}
                        </span>
                      </span>
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            </div>
            <div role="status" aria-live="polite">
              {result}
            </div>
          </div>
        </DialogPanel>
        <DialogFooter>
          {check.data !== null || check.error !== null ? (
            <Button variant="outline" disabled={check.isPending} onClick={check.refresh}>
              <T>Check again</T>
            </Button>
          ) : null}
          <Button onClick={onClose}>
            <T>Done</T>
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}
