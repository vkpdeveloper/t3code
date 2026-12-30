import {
  type PendingSettingsSave,
  settlePendingSettings,
  withPendingSettings,
} from "@t3tools/client-runtime/state/shared-settings";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ServerSettings, ServerSettingsPatch } from "@t3tools/contracts/settings";
import { useEffect, useRef, useState } from "react";

import { alert } from "../../ui/uikit.ts";
import { saveSettingsWrites } from "./settingsWrites.ts";

/** Saves server settings, and returns the environments as they look with every save applied. */
export function useSettingsWriter<
  E extends {
    readonly environmentId: EnvironmentId;
    readonly label: string;
    readonly serverConfig: { readonly settings: ServerSettings };
  },
>(environments: readonly E[]) {
  const [pending, setPending] = useState<readonly PendingSettingsSave[]>([]);
  // Project overrides are replaced whole, so a save must be planned over any other save from the
  // same render.
  const latestPending = useRef(pending);
  const latestEnvironments = useRef(environments);
  useEffect(() => {
    latestEnvironments.current = environments;
  });
  const change = (next: readonly PendingSettingsSave[]) => {
    latestPending.current = next;
    setPending(next);
  };

  /** Resolves whether everything saved. */
  const write = async (
    plan: (environments: readonly E[]) => ReadonlyArray<{
      readonly environmentId: EnvironmentId;
      readonly patch: ServerSettingsPatch;
    }>,
  ): Promise<boolean> => {
    const targets = withPendingSettings(latestEnvironments.current, latestPending.current).map(
      (environment) => ({ environment }),
    );
    const planTargets = (current: readonly { readonly environment: E }[]) =>
      plan(current.map(({ environment }) => environment));
    const saves: readonly PendingSettingsSave[] = planTargets(targets);
    change([...latestPending.current, ...saves]);
    const failure = await saveSettingsWrites(targets, planTargets, (environmentId, result) => {
      const save = saves.find((entry) => entry.environmentId === environmentId);
      if (save === undefined) return;
      const over = latestEnvironments.current.find(
        (environment) => environment.environmentId === environmentId,
      )?.serverConfig.settings;
      change(
        settlePendingSettings(
          latestPending.current,
          save,
          result._tag === "Success" && over !== undefined
            ? { settings: result.value, over }
            : undefined,
        ),
      );
    });
    if (failure !== null) alert(failure.title, failure.message);
    return failure === null;
  };

  return {
    environments: withPendingSettings(environments, pending),
    saving: pending.some((save) => save.saved === undefined),
    write,
  };
}
