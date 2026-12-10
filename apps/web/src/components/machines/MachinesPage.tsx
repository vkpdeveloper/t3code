import { useAtomValue } from "@effect/atom-react";
import type { MachineEntry } from "@t3tools/client-runtime/state/machines";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import {
  AuthSettingsWriteScope,
  LOCAL_MACHINE_CARD_ID,
  type EnvironmentId,
  type EnvironmentMachineKind,
  type MachineCard as AgentCard,
  type MachineHistoryPoint,
} from "@t3tools/contracts";
import { useNavigate } from "@tanstack/react-router";
import { T, plural, part, useGT } from "gt-react";
import { EllipsisIcon, PlusIcon } from "lucide-react";
import { useState } from "react";

import { isElectron } from "../../env";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import {
  deriveProviderInstanceEntries,
  isProviderInstancePickerReady,
} from "../../providerInstances";
import {
  type EnvironmentPresentation,
  useEnvironmentMachines,
  useEnvironmentProviders,
  useEnvironments,
  usePrimaryEnvironmentId,
} from "../../state/environments";
import {
  machinesEnvironment,
  useEnvironmentMachineCards,
  useMachineEntries,
} from "../../state/machines";
import { useEnvironmentScope } from "../../state/session";
import { environmentThreadShells } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { formatElapsedDurationLabel } from "../../timestampFormat";
import { ProviderInstanceIcon } from "../chat/ProviderInstanceIcon";
import { MachineLoadRows, useLiveMachineLoad } from "../chat/ThreadDetailsMachineLoad";
import { UsageRow } from "../chat/ThreadDetailsUsage";
import { ConnectionStatusDot, connectionPhaseDotClassName } from "../ConnectionStatusDot";
import { EnvironmentMachineIcon } from "../EnvironmentMachineIcon";
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "../ui/alert-dialog";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { SidebarInset } from "../ui/sidebar";
import { WorkspaceBreadcrumb, WorkspaceBreadcrumbItem } from "../WorkspaceBreadcrumb";
import { WorkspacePageContainer } from "../WorkspacePageContainer";
import { WorkspacePageHeader } from "../WorkspacePageHeader";
import { AddSshMachineDialog } from "./AddSshMachineDialog";
import { MachineDetailsDialog } from "./MachineDetailsDialog";
import {
  MachineAgentLoad,
  MachineAgentStatus,
  MachineDetailRows,
  MachineTopProcesses,
  useMachineDetailRows,
} from "./MachineAgentRows";

const isConnected = (environment: EnvironmentPresentation) =>
  environment.connection.phase === "connected";

export function MachinesPage() {
  const gt = useGT();
  const navigate = useNavigate();
  const { environments } = useEnvironments();
  const primaryId = usePrimaryEnvironmentId();
  const machineById = useEnvironmentMachines();
  const documentVisible = useDocumentVisible();
  // This computer first, then online machines, so the ones that can report sit on top.
  const machines = environments
    .filter((environment) => environment.entry.enabled)
    .toSorted(
      (left, right) =>
        Number(right.environmentId === primaryId) - Number(left.environmentId === primaryId) ||
        Number(isConnected(right)) - Number(isConnected(left)) ||
        left.label.localeCompare(right.label),
    );
  const entries = useMachineEntries(
    machines.map((environment) => ({
      environmentId: environment.environmentId,
      label: environment.label,
      connected: isConnected(environment),
    })),
    documentVisible,
  );
  // Environments this client reaches have their own cards; the rest come through their servers.
  const listed = new Set(entries.map((entry) => entry.key));
  const direct = machines.filter((environment) =>
    listed.has(`environment:${environment.environmentId}`),
  );
  const reported = entries.filter((entry) => entry.kind === "ssh" || entry.via !== null);
  const online =
    direct.filter(isConnected).length +
    reported.filter((entry) => entry.card?.status === "online").length;
  const [addingSsh, setAddingSsh] = useState(false);
  const primary = machines.find((environment) => environment.environmentId === primaryId);
  // SSH machines belong to the server this app runs with.
  const canAddSsh =
    useEnvironmentScope(primaryId, AuthSettingsWriteScope) &&
    primary !== undefined &&
    isConnected(primary);

  return (
    <SidebarInset
      {...workspaceAreaProps("machines", 1)}
      className="h-dvh min-h-0 overflow-hidden overscroll-y-none"
    >
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden bg-background">
        <WorkspacePageHeader electron={isElectron} className="border-b border-border">
          <WorkspaceBreadcrumb ariaLabel={gt`Machines breadcrumb`}>
            <WorkspaceBreadcrumbItem current>
              <h1 className="truncate">
                <T context="page title, list of connected computers">Machines</T>
              </h1>
            </WorkspaceBreadcrumbItem>
          </WorkspaceBreadcrumb>
          <span className="shrink-0 text-sm text-muted-foreground tabular-nums">
            {gt`${{ count: online }} online`}
          </span>
          <div className="min-w-0 flex-1" />
          <div className="flex items-center [-webkit-app-region:no-drag]">
            <Menu>
              <MenuTrigger render={<Button size="sm" variant="outline" />}>
                <PlusIcon />
                <T>Add machine</T>
              </MenuTrigger>
              <MenuPopup align="end">
                <MenuItem onClick={() => void navigate({ to: "/settings/connections" })}>
                  <T>T3 Code server</T>
                </MenuItem>
                <MenuItem disabled={!canAddSsh} onClick={() => setAddingSsh(true)}>
                  <T>SSH machine</T>
                </MenuItem>
              </MenuPopup>
            </Menu>
            {primaryId !== null ? (
              <AddSshMachineDialog
                open={addingSsh}
                onOpenChange={setAddingSsh}
                environmentId={primaryId}
              />
            ) : null}
          </div>
        </WorkspacePageHeader>

        <div className="topbar-scroll-fade scrollbar-gutter-both min-h-0 flex-1 overflow-y-auto">
          <WorkspacePageContainer width="expanded">
            {machines.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                <T>No machines connected.</T>
              </p>
            ) : (
              <ul className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
                {direct.map((environment) => (
                  <EnvironmentMachineCard
                    key={environment.environmentId}
                    environment={environment}
                    isThisComputer={environment.environmentId === primaryId}
                    machineKind={machineById.get(environment.environmentId) ?? "server"}
                    live={documentVisible}
                  />
                ))}
                {reported.map((entry) => (
                  <ReportedMachineCard key={entry.key} entry={entry} />
                ))}
              </ul>
            )}
          </WorkspacePageContainer>
        </div>
      </div>
    </SidebarInset>
  );
}

function EnvironmentMachineCard(props: {
  readonly environment: EnvironmentPresentation;
  readonly isThisComputer: boolean;
  readonly machineKind: EnvironmentMachineKind;
  readonly live: boolean;
}) {
  const environmentId = props.environment.environmentId;
  const agents = useEnvironmentMachineCards(
    environmentId,
    props.live && isConnected(props.environment),
  );
  const local = agents?.cards.find((card) => card.id === LOCAL_MACHINE_CARD_ID) ?? null;
  return (
    <MachineCard
      {...props}
      agent={local?.status === "online" && local.snapshot !== null ? local : null}
      history={agents?.history[LOCAL_MACHINE_CARD_ID] ?? []}
    />
  );
}

const DETAIL_LIST_CLASS =
  "grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-6 gap-y-2 border-t border-border/60 pt-3 text-xs";

function MachineCard({
  environment,
  isThisComputer,
  machineKind,
  live,
  agent,
  history,
}: {
  readonly environment: EnvironmentPresentation;
  readonly isThisComputer: boolean;
  readonly machineKind: EnvironmentMachineKind;
  readonly live: boolean;
  /** The machine agent's card while it reports; the server's own sample is the fallback. */
  readonly agent: AgentCard | null;
  readonly history: ReadonlyArray<MachineHistoryPoint>;
}) {
  const gt = useGT();
  const environmentId = environment.environmentId;
  const connected = isConnected(environment);
  const load = useLiveMachineLoad(environmentId, live && connected && agent === null);
  const sample = load?.sample ?? null;
  const agentSnapshot = agent?.snapshot ?? null;
  const uptimeSeconds = agentSnapshot?.uptimeSeconds ?? sample?.uptimeSeconds;
  const sampledAt = agentSnapshot?.sampledAt ?? sample?.sampledAt ?? 0;
  const details = [
    isThisComputer ? gt`This computer` : null,
    agent?.osName ?? sample?.osName ?? null,
    uptimeSeconds === undefined
      ? null
      : gt`Up ${{ duration: formatElapsedDurationLabel(new Date(sampledAt - uptimeSeconds * 1000).toISOString(), sampledAt) }}`,
  ].filter((detail) => detail !== null);
  const temperature = sample?.cpuTemperatureCelsius ?? null;
  const [showingDetails, setShowingDetails] = useState(false);

  return (
    <li className="flex min-w-0 flex-col gap-4 rounded-xl border border-border/60 bg-card/40 p-4 shadow-xs/5">
      <div className="flex min-w-0 items-center gap-3">
        <span className="flex size-10 shrink-0 items-center justify-center rounded-lg border border-border/60 bg-background">
          <EnvironmentMachineIcon kind={machineKind} className="size-5 text-muted-foreground" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <h2 className="truncate text-sm font-medium">{environment.label}</h2>
            <ConnectionStatusDot
              dotClassName={connectionPhaseDotClassName(environment.connection.phase)}
              tooltipText={connected ? gt`Online` : gt`Offline`}
            />
          </div>
          <p className="truncate text-xs text-muted-foreground">
            {connected ? details.join(" · ") : gt`Offline`}
          </p>
        </div>
        {agent !== null ? (
          <>
            <Menu>
              <MenuTrigger
                render={<Button size="icon-sm" variant="ghost" aria-label={gt`Machine options`} />}
              >
                <EllipsisIcon />
              </MenuTrigger>
              <MenuPopup align="end">
                <MenuItem onClick={() => setShowingDetails(true)}>
                  <T>Storage and processes</T>
                </MenuItem>
              </MenuPopup>
            </Menu>
            <MachineDetailsDialog
              open={showingDetails}
              onOpenChange={setShowingDetails}
              environmentId={environmentId}
              card={agent}
            />
          </>
        ) : null}
      </div>

      {agent !== null && agentSnapshot !== null ? (
        <>
          <MachineAgentLoad card={agent} snapshot={agentSnapshot} history={history} />
          <MachineTopProcesses snapshot={agentSnapshot} />
        </>
      ) : sample !== null ? (
        <div className="-mx-2.5 grid grid-cols-[auto_minmax(3rem,1fr)_auto] gap-x-3 text-xs">
          <MachineLoadRows snapshot={sample} pressure={load?.pressure} />
          {temperature !== null ? (
            <UsageRow
              label={gt({ context: "machine load row label" })`Temperature`}
              // A CPU near 100 °C is throttling; the bar reads against that ceiling.
              fill={Math.min(100, temperature)}
              tone={temperature >= 90 ? "error" : temperature >= 80 ? "warning" : null}
              muted
              value={`${temperature} °C`}
              tooltip={<span className="text-foreground">{gt`Hottest CPU sensor`}</span>}
            />
          ) : null}
        </div>
      ) : null}

      {connected ? (
        <dl className={DETAIL_LIST_CLASS}>
          <dt className="text-muted-foreground">
            <T>Running</T>
          </dt>
          <dd>
            <RunningThreads environmentId={environmentId} />
          </dd>
          <dt className="text-muted-foreground">
            <T>Agents</T>
          </dt>
          <dd>
            <MachineAgents environmentId={environmentId} />
          </dd>
          {agent !== null ? <AgentDetailRows card={agent} /> : null}
        </dl>
      ) : null}
    </li>
  );
}

function RunningThreads({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  // A count, so the card re-renders only when it changes, not on every thread update.
  const count = useAtomValue(
    environmentThreadShells.threadShellsAtom,
    (shells) =>
      shells.filter((shell) => shell.environmentId === environmentId && isThreadWorking(shell))
        .length,
  );
  if (count === 0) {
    return (
      <span className="text-muted-foreground">
        <T>Idle</T>
      </span>
    );
  }
  return gt`${plural(
    { count },
    {
      one: part`${{ count }} thread`,
      other: part`${{ count }} threads`,
    },
  )}`;
}

function MachineAgents({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const providers = useEnvironmentProviders().get(environmentId) ?? [];
  const agents = deriveProviderInstanceEntries(providers).filter(isProviderInstancePickerReady);
  if (agents.length === 0) {
    return (
      <span className="text-muted-foreground">
        <T>None</T>
      </span>
    );
  }
  return (
    <span className="flex flex-wrap items-center gap-2">
      {agents.map((agent) => (
        <SharedTooltipTrigger
          key={agent.instanceId}
          render={<span className="flex" />}
          label={agent.displayName}
        >
          <ProviderInstanceIcon
            driverKind={agent.driverKind}
            displayName={agent.displayName}
            accentColor={agent.accentColor}
            acpRegistryAgentId={agent.acpRegistryAgentId}
            acpRegistryIconUrl={agent.acpRegistryIconUrl}
            size="compact"
          />
        </SharedTooltipTrigger>
      ))}
    </span>
  );
}

function AgentDetailRows({ card }: { readonly card: AgentCard }) {
  return <MachineDetailRows rows={useMachineDetailRows(card)} />;
}

function SshMachineDetails({ card }: { readonly card: AgentCard }) {
  const rows = useMachineDetailRows(card);
  if (rows.length === 0) return null;
  return (
    <dl className={DETAIL_LIST_CLASS}>
      <MachineDetailRows rows={rows} />
    </dl>
  );
}

const AGENT_DOT_PHASE = {
  online: "connected",
  connecting: "connecting",
  installing: "connecting",
  offline: "offline",
  unsupported: "unsupported",
} as const;

/**
 * A machine a connected environment's server reports: one it reaches over SSH, or an environment
 * it is linked to. Relayed machines are read-only here, since their actions belong to that server.
 */
function ReportedMachineCard({ entry }: { readonly entry: MachineEntry }) {
  const gt = useGT();
  const { environmentId, card, history, via } = entry;
  const [removing, setRemoving] = useState(false);
  const [showingDetails, setShowingDetails] = useState(false);
  const owned = entry.kind === "ssh" && via === null;
  const canRemove = useEnvironmentScope(environmentId, AuthSettingsWriteScope) && owned;
  const remove = useAtomCommand(machinesEnvironment.remove);
  const snapshot = card?.status === "online" ? card.snapshot : null;
  const showDetails = owned && snapshot !== null;
  const status =
    card === null ? (
      (entry.error ?? gt`Offline`)
    ) : snapshot === null ? (
      <MachineAgentStatus card={card} />
    ) : null;
  const details =
    card === null || snapshot === null
      ? []
      : [
          entry.kind === "ssh" ? gt`SSH` : null,
          card.osName,
          gt`Up ${{ duration: formatElapsedDurationLabel(new Date(snapshot.sampledAt - snapshot.uptimeSeconds * 1000).toISOString(), snapshot.sampledAt) }}`,
          card.latencyMs === null ? null : gt`${{ latency: card.latencyMs }} ms`,
        ].filter((detail) => detail !== null);
  const viaLabel = via === null ? null : gt`via ${{ name: via.label }}`;

  return (
    <li className="flex min-w-0 flex-col gap-4 rounded-xl border border-border/60 bg-card/40 p-4 shadow-xs/5">
      <div className="flex min-w-0 items-center gap-3">
        <span className="flex size-10 shrink-0 items-center justify-center rounded-lg border border-border/60 bg-background">
          <EnvironmentMachineIcon kind="server" className="size-5 text-muted-foreground" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <h2 className="truncate text-sm font-medium">{entry.label}</h2>
            <ConnectionStatusDot
              dotClassName={connectionPhaseDotClassName(
                card === null ? "offline" : AGENT_DOT_PHASE[card.status],
              )}
              tooltipText={card?.status === "online" ? gt`Online` : gt`Offline`}
            />
          </div>
          <p className="truncate text-xs text-muted-foreground">
            {status === null ? (
              [...details, viaLabel].filter((detail) => detail !== null).join(" · ")
            ) : (
              <>
                {status}
                {viaLabel === null ? null : ` · ${viaLabel}`}
              </>
            )}
          </p>
        </div>
        {canRemove || showDetails ? (
          <Menu>
            <MenuTrigger
              render={<Button size="icon-sm" variant="ghost" aria-label={gt`Machine options`} />}
            >
              <EllipsisIcon />
            </MenuTrigger>
            <MenuPopup align="end">
              {showDetails ? (
                <MenuItem onClick={() => setShowingDetails(true)}>
                  <T>Storage and processes</T>
                </MenuItem>
              ) : null}
              {canRemove ? (
                <MenuItem variant="destructive" onClick={() => setRemoving(true)}>
                  <T>Remove</T>
                </MenuItem>
              ) : null}
            </MenuPopup>
          </Menu>
        ) : null}
      </div>

      {card !== null && snapshot !== null ? (
        <>
          <MachineAgentLoad card={card} snapshot={snapshot} history={history} />
          <MachineTopProcesses snapshot={snapshot} />
          <SshMachineDetails card={card} />
        </>
      ) : null}

      {showDetails && card !== null ? (
        <MachineDetailsDialog
          open={showingDetails}
          onOpenChange={setShowingDetails}
          environmentId={environmentId}
          card={card}
        />
      ) : null}
      <AlertDialog open={removing} onOpenChange={setRemoving}>
        <AlertDialogPopup>
          <AlertDialogHeader>
            <AlertDialogTitle>{gt`Remove ${{ name: entry.label }}?`}</AlertDialogTitle>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogClose render={<Button variant="outline" />}>
              <T>Cancel</T>
            </AlertDialogClose>
            <Button
              variant="destructive"
              onClick={() => {
                setRemoving(false);
                if (card !== null) void remove({ environmentId, input: { id: card.id } });
              }}
            >
              <T>Remove</T>
            </Button>
          </AlertDialogFooter>
        </AlertDialogPopup>
      </AlertDialog>
    </li>
  );
}
