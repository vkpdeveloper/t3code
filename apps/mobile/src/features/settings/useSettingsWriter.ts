import { useGT } from "gt-react-native";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ServerSettings, ServerSettingsPatch } from "@t3tools/contracts/settings";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  type PendingSettingsSave,
  settlePendingSettings,
  withPendingSettings,
} from "@t3tools/client-runtime/state/shared-settings";
import { useEffect, useRef, useState } from "react";

import * as Dialog from "../../components/ui/Dialog";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";

/** Saves server settings, and returns the environments as they look with every save applied. */
export function useSettingsWriter<
  E extends {
    readonly environmentId: EnvironmentId;
    readonly label: string;
    readonly serverConfig: { readonly settings: ServerSettings };
  },
>(selected: readonly E[]) {
  const gt = useGT();
  const updateSettings = useAtomCommand(serverEnvironment.updateSettings, {
    label: "environment settings update",
    reportFailure: true,
  });
  const [pending, setPending] = useState<readonly PendingSettingsSave[]>([]);
  // Project overrides are replaced whole, so a save must be planned over any other save from the
  // same render.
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

  const persist = async (save: PendingSettingsSave) => {
    const find = () =>
      latestSelected.current.find(
        (environment) => environment.environmentId === save.environmentId,
      );
    const label = find()?.label ?? save.environmentId;
    change([...latestPending.current, save]);
    const result = await updateSettings({
      environmentId: save.environmentId,
      input: { patch: save.patch },
    });
    const over = find()?.serverConfig.settings;
    change(
      settlePendingSettings(
        latestPending.current,
        save,
        result._tag === "Success" && over !== undefined
          ? { settings: result.value, over }
          : undefined,
      ),
    );
    if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return null;
    const error = squashAtomCommandFailure(result);
    return gt`${{ environment: label }}: ${{ error: error instanceof Error ? error.message : String(error) }}`;
  };

  const write = async (
    plan: (environments: readonly E[]) => readonly {
      readonly environmentId: EnvironmentId;
      readonly patch: ServerSettingsPatch;
    }[],
  ) => {
    const writes = plan(withPendingSettings(latestSelected.current, latestPending.current));
    const outcomes = await Promise.all(writes.map(persist));
    const failures = outcomes.filter((outcome) => outcome !== null);
    if (failures.length > 0) {
      Dialog.alert(gt`Could not save settings`, failures.join("\n\n"));
    }
  };

  return { environments: withPendingSettings(selected, pending), write };
}
