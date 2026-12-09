import { BOT_SECRET_WS_METHODS, type BotId, type EnvironmentId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import type { Atom } from "effect/reactivity";

import type { EnvironmentRegistry } from "../connection/registry.ts";
import { createEnvironmentRpcCommand, createEnvironmentRpcQueryAtomFamily } from "./runtime.ts";

/** A bot's secret names and times. Values are write-only: no client can read one back. */
export function createBotSecretEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  const list = createEnvironmentRpcQueryAtomFamily(runtime, {
    label: "environment-data:bot-secrets:list",
    tag: BOT_SECRET_WS_METHODS.list,
  });
  const refreshList = (
    target: { readonly environmentId: EnvironmentId; readonly input: { readonly botId: BotId } },
    registry: { readonly refresh: (atom: Atom.Atom<unknown>) => void },
  ) =>
    Effect.sync(() =>
      registry.refresh(
        list({ environmentId: target.environmentId, input: { botId: target.input.botId } }),
      ),
    );
  return {
    list,
    set: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-secrets:set",
      tag: BOT_SECRET_WS_METHODS.set,
      onSuccess: refreshList,
    }),
    delete: createEnvironmentRpcCommand(runtime, {
      label: "environment-command:bot-secrets:delete",
      tag: BOT_SECRET_WS_METHODS.delete,
      onSuccess: refreshList,
    }),
  };
}
