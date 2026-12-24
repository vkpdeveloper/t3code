import {
  type PendingSettingsSave,
  settlePendingSettings,
  withPendingSettings,
} from "@t3tools/client-runtime/state/shared-settings";
import { runAtomCommand, squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ServerSettings, ServerSettingsPatch } from "@t3tools/contracts/settings";
import { msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";

import { m } from "../../i18n/messages.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { alert } from "../../ui/uikit.ts";

/** Saves server settings, and returns the environments as they look with every save applied. */
export function useSettingsWriter<
  E extends {
    readonly environmentId: EnvironmentId;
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

  const write = (
    plan: (environments: readonly E[]) => ReadonlyArray<{
      readonly environmentId: EnvironmentId;
      readonly patch: ServerSettingsPatch;
    }>,
  ) => {
    for (const save of plan(
      withPendingSettings(latestEnvironments.current, latestPending.current),
    )) {
      change([...latestPending.current, save]);
      void runAtomCommand(
        appAtomRegistry,
        serverEnvironment.updateSettings,
        { environmentId: save.environmentId, input: { patch: save.patch } },
        { reportFailure: false },
      ).then((result) => {
        const over = latestEnvironments.current.find(
          (environment) => environment.environmentId === save.environmentId,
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
        if (result._tag !== "Failure") return;
        const cause = squashAtomCommandFailure(result);
        alert(
          m(msg("Could not save settings")),
          cause instanceof Error ? cause.message : String(cause),
        );
      });
    }
  };

  return { environments: withPendingSettings(environments, pending), write };
}
