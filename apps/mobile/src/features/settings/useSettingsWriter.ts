import { useGT, useMessages } from "gt-react-native";
import { environmentWriteFailure } from "@t3tools/client-runtime/environment-matrix";
import {
  createSettingsSaveQueue,
  saveScopedWrites,
} from "@t3tools/client-runtime/settings-save-queue";
import {
  type PendingSettingsSave,
  settlePendingSettings,
  withPendingSettings,
} from "@t3tools/client-runtime/state/shared-settings";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ServerSettings, ServerSettingsPatch } from "@t3tools/contracts/settings";
import { useEffect, useRef, useState } from "react";

import { appAtomRegistry } from "../../state/atom-registry";
import * as Dialog from "../../components/ui/Dialog";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import type { ScopedMobileSettingsTarget } from "./settings-scoped-server";

/** Every save that sends a setting whole goes through this, so none is built from older settings. */
export const queueSettingsSave = createSettingsSaveQueue((environmentId) =>
  appAtomRegistry.get(serverEnvironment.settingsValueAtom(environmentId)),
);

type SettingsPlan<Target> = (targets: readonly Target[]) => readonly {
  readonly environmentId: EnvironmentId;
  readonly patch: ServerSettingsPatch;
}[];

function useUpdateSettings() {
  const updateSettings = useAtomCommand(serverEnvironment.updateSettings, {
    label: "environment settings update",
    reportFailure: true,
  });
  return (environmentId: EnvironmentId, patch: ServerSettingsPatch) =>
    updateSettings({ environmentId, input: { patch } });
}

/** Shows the writes that did not land and returns whether all of them did. */
function useReportFailures() {
  const gt = useGT();
  const m = useMessages();
  return ({ failed }: Awaited<ReturnType<typeof saveScopedWrites>>) => {
    // An interrupted write has neither; the lost connection already shows.
    const failures = failed.filter(({ error, refused }) => refused || error !== undefined);
    if (failures.length > 0) {
      Dialog.alert(
        gt`Could not save settings`,
        failures
          .map(
            ({ environment, reason }) =>
              gt`${{ environment: environment.label }}: ${{ error: reason(m) }}`,
          )
          .join("\n\n"),
      );
    }
    return failed.length === 0;
  };
}

/** For a form: resolves what to show when a write did not land, or null once all did. */
export function useSettingsSave() {
  const m = useMessages();
  const update = useUpdateSettings();
  return async (
    targets: readonly ScopedMobileSettingsTarget[],
    plan: SettingsPlan<ScopedMobileSettingsTarget>,
  ) =>
    environmentWriteFailure(await saveScopedWrites(targets, plan, queueSettingsSave, update), m)
      ?.message ?? null;
}

/** Saves to each environment and resolves to whether all of them took it. */
export function useSettingsWriter() {
  const update = useUpdateSettings();
  const reportFailures = useReportFailures();
  return async (
    targets: readonly ScopedMobileSettingsTarget[],
    plan: SettingsPlan<ScopedMobileSettingsTarget>,
  ) => reportFailures(await saveScopedWrites(targets, plan, queueSettingsSave, update));
}

/**
 * Like `useSettingsWriter`, and returns the environments as they look with every save applied. A
 * save shows at once and goes back if it fails.
 */
export function useInstantSettingsWriter<
  E extends {
    readonly environmentId: EnvironmentId;
    readonly label: string;
    readonly serverConfig: { readonly settings: ServerSettings };
  },
>(selected: readonly E[]) {
  const update = useUpdateSettings();
  const reportFailures = useReportFailures();
  const [pending, setPending] = useState<readonly PendingSettingsSave[]>([]);
  // Project overrides are replaced whole, so a save must show over any other save from the same
  // render.
  const latestPending = useRef(pending);
  const latestSelected = useRef(selected);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- publishes the committed environments to a ref that saves still in flight read when they settle
  useEffect(() => {
    latestSelected.current = selected;
  });
  const change = (next: readonly PendingSettingsSave[]) => {
    latestPending.current = next;
    setPending(next);
  };

  /** Resolves whether everything saved. */
  const write = async (plan: SettingsPlan<E>) => {
    const saves: readonly PendingSettingsSave[] = plan(
      withPendingSettings(selected, latestPending.current),
    );
    if (saves.length === 0) return true;
    change([...latestPending.current, ...saves]);
    const outcome = await saveScopedWrites(
      selected.map((environment) => ({ environment })),
      (targets) => plan(targets.map(({ environment }) => environment)),
      queueSettingsSave,
      async (environmentId, patch) => {
        const result = await update(environmentId, patch);
        const save = saves.find((entry) => entry.environmentId === environmentId);
        const over = latestSelected.current.find(
          (environment) => environment.environmentId === environmentId,
        )?.serverConfig.settings;
        if (save !== undefined) {
          change(
            settlePendingSettings(
              latestPending.current,
              save,
              result._tag === "Success" && over !== undefined
                ? { settings: result.value, over }
                : undefined,
            ),
          );
        }
        return result;
      },
    );
    return reportFailures(outcome);
  };

  return { environments: withPendingSettings(selected, pending), write };
}
