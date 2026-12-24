import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { T, useGT } from "gt-react";

import { useUpdateEnvironmentSettings } from "../../hooks/useSettings";
import { useEnvironments } from "../../state/environments";
import { Button } from "../ui/button";

/**
 * Machines that cannot take a bot yet, with the reason, so a machine missing from a picker is
 * never a mystery. A connected machine with Bots off can be turned on from here.
 */
export function BotMachinesNotReady({
  ready,
}: {
  readonly ready: ReadonlyArray<{ readonly environmentId: EnvironmentId }>;
}) {
  const { environments } = useEnvironments();
  const readyIds = new Set(ready.map((environment) => environment.environmentId));
  const missing = environments.filter((environment) => !readyIds.has(environment.environmentId));
  if (missing.length === 0) return null;
  return (
    <ul className="space-y-1 text-xs text-muted-foreground">
      {missing.map((environment) => (
        <MachineNotReadyRow
          key={environment.environmentId}
          environmentId={environment.environmentId}
          label={environment.label}
          connected={environment.connection.phase === "connected"}
        />
      ))}
    </ul>
  );
}

function MachineNotReadyRow(props: {
  readonly environmentId: EnvironmentId;
  readonly label: string;
  readonly connected: boolean;
}) {
  const gt = useGT();
  const updateSettings = useUpdateEnvironmentSettings(props.environmentId);
  return (
    <li className="flex items-center justify-between gap-2">
      <span className="min-w-0 truncate">
        {props.connected
          ? gt`${{ machine: props.label }}: Bots is off`
          : gt`${{ machine: props.label }}: not connected`}
      </span>
      {props.connected ? (
        <Button size="xs" variant="outline" onClick={() => updateSettings({ botsEnabled: true })}>
          <T>Turn on Bots</T>
        </Button>
      ) : null}
    </li>
  );
}
