import {
  environmentWriteFailure,
  type WrittenEnvironment,
} from "@t3tools/client-runtime/environment-matrix";
import {
  createSettingsSaveQueue,
  saveScopedWrites,
} from "@t3tools/client-runtime/settings-save-queue";
import { type AtomCommandResult, runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ServerSettings, ServerSettingsPatch } from "@t3tools/contracts/settings";

import { m } from "../../i18n/messages.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";

/** Every save that sends a setting whole goes through this, so none is built from older settings. */
export const queueSettingsSave = createSettingsSaveQueue((environmentId) =>
  appAtomRegistry.get(serverEnvironment.settingsValueAtom(environmentId)),
);

/** Resolves what to show when a write did not land, or null once all did. */
export async function saveSettingsWrites<
  Target extends {
    readonly environment: WrittenEnvironment & {
      readonly serverConfig: { readonly settings: ServerSettings };
    };
  },
>(
  targets: ReadonlyArray<Target>,
  plan: (targets: ReadonlyArray<Target>) => ReadonlyArray<{
    readonly environmentId: EnvironmentId;
    readonly patch: ServerSettingsPatch;
  }>,
  onAnswer?: (
    environmentId: EnvironmentId,
    result: AtomCommandResult<ServerSettings, unknown>,
  ) => void,
) {
  const outcome = await saveScopedWrites(
    targets,
    plan,
    queueSettingsSave,
    async (environmentId, patch) => {
      const result = await runAtomCommand(
        appAtomRegistry,
        serverEnvironment.updateSettings,
        { environmentId, input: { patch } },
        { reportFailure: false },
      );
      onAnswer?.(environmentId, result);
      return result;
    },
  );
  const failure = environmentWriteFailure(outcome, m);
  // A write to one of several selected environments, such as revoking an approval, names it.
  const [only] = [...outcome.saved, ...outcome.failed.map(({ environment }) => environment)];
  return failure !== null &&
    only !== undefined &&
    outcome.saved.length + outcome.failed.length === 1 &&
    targets.some(({ environment }) => environment.environmentId !== only.environmentId)
    ? { ...failure, message: `${only.label}: ${failure.message}` }
    : failure;
}
