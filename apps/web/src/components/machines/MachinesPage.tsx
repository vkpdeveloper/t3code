import { useAtomValue } from "@effect/atom-react";
import type { MachineEntry } from "@t3tools/client-runtime/state/machines";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { formatElapsedDurationLabel } from "@t3tools/client-runtime/relative-time";
import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import { AuthSettingsWriteScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { EnvironmentMachineKind } from "@t3tools/contracts/environment";
import {
  LOCAL_MACHINE_CARD_ID,
  type MachineCard as AgentCard,
  type MachineHistoryPoint,
} from "@t3tools/contracts/machineAgent";
import type { HostResourcesSnapshot } from "@t3tools/contracts/resourceTelemetry";
import { Link, useNavigate } from "@tanstack/react-router";
import { T, useGT } from "gt-react";
import { EllipsisIcon, PlusIcon } from "~/lib/icons";
import { useState } from "react";

import { isElectron } from "../../env";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { cn } from "../../lib/utils";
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
import { buildThreadRouteParams } from "../../threadRoutes";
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
  CpuGraph,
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
        <WorkspacePageHeader electron={isElectron} className="border-b border-hairline">
          <WorkspaceBreadcrumb ariaLabel={gt`Machines breadcrumb`}>
            <WorkspaceBreadcrumbItem current>
              <h1 className="truncate text-15 font-semibold">
                <T context="page title, list of connected computers">Machines</T>
              </h1>
            </WorkspaceBreadcrumbItem>
          </WorkspaceBreadcrumb>
          <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
            {gt`${{ count: online }} online`}
          </span>
          <div className="min-w-0 flex-1" />
          <div className="flex items-center [-webkit-app-region:no-drag]">
            <Menu>
              <MenuTrigger render={<Button size="sm" />}>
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
          <WorkspacePageContainer width="expanded" className="max-w-none gap-4 pt-4">
            {machines.length === 0 ? (
              <p className="text-13 text-muted-foreground">
                <T>No machines connected.</T>
              </p>
            ) : (
              <ul className="grid items-start gap-3 md:grid-cols-2 xl:grid-cols-3">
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

const CARD_CLASS =
  "panel-surface flex min-w-0 flex-col gap-3 rounded-xl p-4 motion-safe:animate-rise-in";
const ICON_TILE_CLASS =
  "flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent text-secondary-label";
const SECTION_CLASS = "flex min-w-0 flex-col gap-1.5 border-t border-hairline pt-3";
const SECTION_LABEL_CLASS = "text-xs text-muted-foreground";
const DETAIL_LIST_CLASS =
  "grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-6 gap-y-1.5 border-t border-hairline pt-3 text-xs";

// The server's own sample carries no history, so the card keeps the samples its existing
// subscription delivers: 15 minutes at most, and nothing is fetched for it.
const SAMPLE_HISTORY_LIMIT = 90;
type CpuPoint = Pick<MachineHistoryPoint, "sampledAt" | "cpuUtilization">;
const sampleHistory = new Map<EnvironmentId, ReadonlyArray<CpuPoint>>();

function recordCpuSample(
  environmentId: EnvironmentId,
  sample: HostResourcesSnapshot | null,
): ReadonlyArray<CpuPoint> {
  const held = sampleHistory.get(environmentId) ?? [];
  if (sample === null || sample.sampledAt <= (held.at(-1)?.sampledAt ?? 0)) return held;
  const next = [
    ...held,
    { sampledAt: sample.sampledAt, cpuUtilization: sample.cpuUtilization },
  ].slice(-SAMPLE_HISTORY_LIMIT);
  sampleHistory.set(environmentId, next);
  return next;
}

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
  const sampled = recordCpuSample(environmentId, sample);
  const [showingDetails, setShowingDetails] = useState(false);

  return (
    <li className={cn(CARD_CLASS, !connected && "opacity-60")}>
      <div className="flex min-w-0 items-center gap-3">
        <span className={ICON_TILE_CLASS}>
          <EnvironmentMachineIcon kind={machineKind} className="size-4" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <h2 className="truncate text-13 font-semibold">{environment.label}</h2>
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
          <MachineLoadRows
            snapshot={sample}
            pressure={load?.pressure}
            afterCpu={<CpuGraph points={sampled} />}
          />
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
        <>
          <section className={SECTION_CLASS}>
            <div className="flex min-w-0 items-center gap-2">
              <h3 className={SECTION_LABEL_CLASS}>
                <T>Running here</T>
              </h3>
              <span className="ml-auto flex">
                <MachineAgents environmentId={environmentId} />
              </span>
            </div>
            <RunningThreads environmentId={environmentId} />
          </section>
          {agent !== null ? <AgentDetails card={agent} /> : null}
        </>
      ) : null}
    </li>
  );
}

const RUNNING_THREAD_LIMIT = 4;

/**
 * The machine's threads that are at work or waiting on the user, as one string, so the card
 * renders again only when a title or a status changes and not on every thread update.
 */
function runningThreadsKey(
  shells: ReadonlyArray<EnvironmentThreadShell>,
  environmentId: EnvironmentId,
): string {
  const rows: string[] = [];
  for (const shell of shells) {
    if (shell.environmentId !== environmentId) continue;
    const needsUser =
      shell.hasPendingApprovals ||
      shell.hasPendingUserInput ||
      shell.pendingSubagentRequest != null;
    if (!needsUser && !isThreadWorking(shell)) continue;
    rows.push(JSON.stringify([shell.id, needsUser, shell.title]));
  }
  return rows.join("\n");
}

function RunningThreads({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  const key = useAtomValue(environmentThreadShells.threadShellsAtom, (shells) =>
    runningThreadsKey(shells, environmentId),
  );
  if (key === "") {
    return (
      <p className="text-xs text-muted-foreground/70">
        <T context="machine has no running threads">Idle</T>
      </p>
    );
  }
  const threads = key
    .split("\n")
    .map((row) => JSON.parse(row) as [id: ThreadId, needsUser: boolean, title: string])
    // Threads waiting on the user lead: they are the ones to act on.
    .toSorted((left, right) => Number(right[1]) - Number(left[1]));
  const hidden = threads.length - RUNNING_THREAD_LIMIT;
  return (
    <ul className="-mx-1.5 flex min-w-0 flex-col">
      {threads.slice(0, RUNNING_THREAD_LIMIT).map(([id, needsUser, title]) => (
        <li key={id} className="min-w-0">
          <Link
            to="/$environmentId/$threadId"
            params={buildThreadRouteParams(scopeThreadRef(environmentId, id))}
            className="flex h-7 min-w-0 items-center gap-2 rounded-md px-1.5 text-13 outline-none transition-colors duration-150 hover:bg-accent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
          >
            <span
              aria-hidden
              className={cn(
                "size-1.5 shrink-0 rounded-full",
                needsUser ? "bg-warning" : "bg-primary",
              )}
            />
            <span className="min-w-0 flex-1 truncate">{title}</span>
            <span
              className={cn(
                "shrink-0 text-xs",
                needsUser ? "text-warning-foreground" : "text-muted-foreground",
              )}
            >
              {needsUser
                ? gt({ context: "thread status, waiting on the user" })`Needs you`
                : gt({ context: "thread status" })`Working`}
            </span>
          </Link>
        </li>
      ))}
      {hidden > 0 ? (
        <li className="px-1.5 text-xs text-muted-foreground/70">{gt`${{ count: hidden }} more`}</li>
      ) : null}
    </ul>
  );
}

function MachineAgents({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const providers = useEnvironmentProviders().get(environmentId) ?? [];
  const agents = deriveProviderInstanceEntries(providers).filter(isProviderInstancePickerReady);
  if (agents.length === 0) return null;
  return (
    <span className="flex flex-wrap items-center gap-1.5">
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

function AgentDetails({ card }: { readonly card: AgentCard }) {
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
    <li className={cn(CARD_CLASS, card?.status !== "online" && "opacity-60")}>
      <div className="flex min-w-0 items-center gap-3">
        <span className={ICON_TILE_CLASS}>
          <EnvironmentMachineIcon kind="server" className="size-4" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <h2 className="truncate text-13 font-semibold">{entry.label}</h2>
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
          <AgentDetails card={card} />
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
