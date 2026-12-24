import { useAtomValue } from "@effect/atom-react";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import {
  machineHealthLabel,
  type MachineHealthLevel,
  machineProblemTitle,
  machineSilenceLabel,
  machineSummary,
  type MachineVital,
  machineVitals,
} from "@t3tools/client-runtime/machine-presentation";
import type { MachineListEntry } from "@t3tools/client-runtime/state/machines";
import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import { AuthSettingsWriteScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { Link, useNavigate } from "@tanstack/react-router";
import { T, useGT, useMessages } from "gt-react";
import { memo, useState } from "react";
import { EllipsisIcon, PlusIcon } from "~/lib/icons";
import { isElectron } from "../../env";
import { useDocumentVisible } from "../../hooks/useDocumentVisible";
import { cn } from "../../lib/utils";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import {
  deriveProviderInstanceEntries,
  isProviderInstancePickerReady,
} from "../../providerInstances";
import {
  useEnvironmentProviders,
  usePrimaryEnvironment,
  usePrimaryEnvironmentId,
} from "../../state/environments";
import { machinesEnvironment, useMachines } from "../../state/machines";
import { useEnvironmentScope } from "../../state/session";
import { environmentThreadShells } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { ProviderInstanceIcon } from "../chat/ProviderInstanceIcon";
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
import { LEVEL_BAR_CLASS, LEVEL_TEXT_CLASS, LevelIcon } from "./MachineLevel";

const CARD_PROBLEMS = 3;

export function MachinesPage() {
  const gt = useGT();
  const navigate = useNavigate();
  const primaryId = usePrimaryEnvironmentId();
  const primary = usePrimaryEnvironment();
  const { ready, entries, groups } = useMachines(useDocumentVisible());
  const sections = [
    {
      key: "attention",
      title: gt({ context: "section title, machines with problems" })`Needs attention`,
      entries: groups.attention,
    },
    {
      key: "healthy",
      title: gt({ context: "section title, machines without problems" })`Healthy`,
      entries: groups.healthy,
    },
    {
      key: "silent",
      title: gt({ context: "health of a computer" })`No live data`,
      entries: groups.silent,
    },
  ].filter((section) => section.entries.length > 0);
  const online = entries.filter(
    ({ health }) => health.level !== "offline" && health.level !== "connecting",
  ).length;
  const [addingSsh, setAddingSsh] = useState(false);
  // SSH machines belong to the server this app runs with.
  const canAddSsh =
    useEnvironmentScope(primaryId, AuthSettingsWriteScope) &&
    primary?.connection.phase === "connected";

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
          <span className="shrink-0 text-xs text-muted-foreground tabular-nums max-sm:hidden">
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
          <WorkspacePageContainer width="expanded" className="max-w-none gap-6 pt-4">
            {entries.length === 0 && ready ? (
              <p className="text-13 text-muted-foreground">
                <T>No machines connected.</T>
              </p>
            ) : null}
            {sections.map((section) => (
              <section key={section.key} className="flex flex-col gap-2">
                <h2 className="text-xs font-medium text-muted-foreground">{section.title}</h2>
                <ul className="grid items-start gap-3 md:grid-cols-2 xl:grid-cols-3">
                  {section.entries.map((entry) => (
                    <MachineCard
                      key={entry.key}
                      entry={entry}
                      isThisComputer={
                        entry.kind === "environment" && entry.environmentId === primaryId
                      }
                    />
                  ))}
                </ul>
              </section>
            ))}
          </WorkspacePageContainer>
        </div>
      </div>
    </SidebarInset>
  );
}

const TILE_CLASS = {
  critical: "bg-error-surface text-error-foreground",
  warning: "bg-warning-surface text-warning-foreground",
  good: "bg-accent text-secondary-label",
  offline: "bg-accent text-muted-foreground/70",
  connecting: "bg-accent text-muted-foreground/70",
  unknown: "bg-accent text-muted-foreground/70",
} as const satisfies Record<MachineHealthLevel, string>;

// An entry keeps its identity until its machine changes, so a sample re-renders only its card.
const MachineCard = memo(function MachineCard({
  entry,
  isThisComputer,
}: {
  readonly entry: MachineListEntry;
  readonly isThisComputer: boolean;
}) {
  const gt = useGT();
  const m = useMessages();
  const { environmentId, health, card } = entry;
  const [showingDetails, setShowingDetails] = useState(false);
  const vitals = machineVitals(entry, health);
  const hidden = health.problems.length - CARD_PROBLEMS;
  const summary = [isThisComputer ? gt`This computer` : null, machineSummary(entry, m)]
    .filter(Boolean)
    .join(" · ");
  const ownEnvironment = entry.kind === "environment" && entry.via === null;
  return (
    <li className="panel-surface flex min-w-0 flex-col gap-3 rounded-xl p-4 motion-safe:animate-rise-in">
      <div className="grid min-w-0 grid-cols-[auto_1fr_auto] items-center gap-x-3">
        <span
          className={cn(
            "flex size-8 items-center justify-center rounded-lg",
            summary !== "" && "row-span-2 self-start",
            TILE_CLASS[health.level],
          )}
        >
          <EnvironmentMachineIcon kind={entry.machineKind} className="size-4" />
        </span>
        <div className="flex min-w-0 items-center gap-1.5">
          <h3
            dir="auto"
            className="line-clamp-3 min-w-0 text-13 font-semibold [overflow-wrap:anywhere]"
          >
            {entry.label}
          </h3>
          {health.level === "good" ? (
            <LevelIcon level="good" label={machineHealthLabel("good", m)} />
          ) : null}
        </div>
        <div className="flex h-5 items-center self-start">
          <Button
            size="compact"
            variant="ghost"
            aria-label={gt`Details for ${{ name: entry.label }}`}
            onClick={() => setShowingDetails(true)}
          >
            <T>Details</T>
          </Button>
          {entry.kind === "ssh" && entry.via === null && card !== null ? (
            <RemoveMachineMenu environmentId={environmentId} id={card.id} label={entry.label} />
          ) : null}
        </div>
        {summary === "" ? null : (
          <p className="col-span-2 text-xs text-pretty text-muted-foreground [overflow-wrap:anywhere]">
            {summary}
          </p>
        )}
      </div>

      {health.silence === null && health.problems.length === 0 ? null : (
        <ul className="flex min-w-0 flex-col gap-1 text-13">
          {health.problems.slice(0, CARD_PROBLEMS).map((problem) => (
            <Note
              key={problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind}
              level={problem.level}
              text={machineProblemTitle(problem, m)}
            />
          ))}
          {hidden > 0 ? (
            <li className="pl-5 text-xs text-muted-foreground">{gt`${{ count: hidden }} more`}</li>
          ) : null}
          {health.silence === null ? null : (
            <Note level={health.level} text={machineSilenceLabel(health.silence, m)} />
          )}
        </ul>
      )}

      {vitals === null ? null : (
        <dl className="grid grid-cols-3 gap-4 text-xs">
          <Vital label={gt({ context: "machine load row label" })`CPU`} vital={vitals.cpu} />
          <Vital
            label={gt({ context: "short label for a computer's memory" })`RAM`}
            vital={vitals.memory}
          />
          <Vital label={gt({ context: "machine load row label" })`Disk`} vital={vitals.disk} />
        </dl>
      )}

      {ownEnvironment && entry.reachable ? <RunningHere environmentId={environmentId} /> : null}

      <MachineDetailsDialog open={showingDetails} onOpenChange={setShowingDetails} entry={entry} />
    </li>
  );
});

function Note(props: { readonly level: MachineHealthLevel; readonly text: string }) {
  const { level } = props;
  return (
    <li className="flex min-w-0 items-start gap-1.5">
      <LevelIcon level={level} className="mt-[3px]" />
      <span
        className={cn(
          "min-w-0 [overflow-wrap:anywhere]",
          level === "critical" || level === "warning"
            ? LEVEL_TEXT_CLASS[level]
            : "text-muted-foreground",
        )}
      >
        {props.text}
      </span>
    </li>
  );
}

/** One of the same three columns in every card, so machines compare at a glance. */
function Vital(props: { readonly label: string; readonly vital: MachineVital }) {
  const { percent, level } = props.vital;
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex min-w-0 gap-1">
        <dt className="min-w-0 flex-1 truncate text-muted-foreground">{props.label}</dt>
        <dd
          className={cn(
            "tabular-nums",
            level === null ? "text-foreground/80" : ["font-semibold", LEVEL_TEXT_CLASS[level]],
          )}
        >
          {percent === null ? "…" : `${percent}%`}
        </dd>
      </div>
      <span
        aria-hidden
        className="relative h-[3px] overflow-hidden rounded-full bg-muted-foreground/30 dark:bg-muted-foreground/20"
      >
        <span
          className={cn(
            "absolute inset-y-0 left-0 rounded-full",
            level === null ? "bg-muted-foreground" : LEVEL_BAR_CLASS[level],
          )}
          style={{ width: `${percent ?? 0}%` }}
        />
      </span>
    </div>
  );
}

function RemoveMachineMenu(props: {
  readonly environmentId: EnvironmentId;
  readonly id: string;
  readonly label: string;
}) {
  const gt = useGT();
  const { environmentId, id, label } = props;
  const [removing, setRemoving] = useState(false);
  const canRemove = useEnvironmentScope(environmentId, AuthSettingsWriteScope);
  const remove = useAtomCommand(machinesEnvironment.remove);
  if (!canRemove) return null;
  return (
    <>
      <Menu>
        <MenuTrigger
          render={<Button size="icon-sm" variant="ghost" aria-label={gt`Machine options`} />}
        >
          <EllipsisIcon />
        </MenuTrigger>
        <MenuPopup align="end">
          <MenuItem variant="destructive" onClick={() => setRemoving(true)}>
            <T>Remove</T>
          </MenuItem>
        </MenuPopup>
      </Menu>
      <AlertDialog open={removing} onOpenChange={setRemoving}>
        <AlertDialogPopup>
          <AlertDialogHeader>
            <AlertDialogTitle>{gt`Remove ${{ name: label }}?`}</AlertDialogTitle>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogClose render={<Button variant="outline" />}>
              <T>Cancel</T>
            </AlertDialogClose>
            <Button
              variant="destructive"
              onClick={() => {
                setRemoving(false);
                void remove({ environmentId, input: { id } });
              }}
            >
              <T>Remove</T>
            </Button>
          </AlertDialogFooter>
        </AlertDialogPopup>
      </AlertDialog>
    </>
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

/** What runs on the machine, and the agents it has. */
function RunningHere({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const key = useAtomValue(environmentThreadShells.threadShellsAtom, (shells) =>
    runningThreadsKey(shells, environmentId),
  );
  return (
    <section className="flex min-w-0 flex-col gap-1.5 border-t border-hairline pt-3">
      <div className="flex min-w-0 items-center gap-2">
        <h4 className="text-xs text-muted-foreground">
          {key === "" ? <T>No threads running</T> : <T>Running here</T>}
        </h4>
        <span className="ml-auto flex">
          <MachineAgents environmentId={environmentId} />
        </span>
      </div>
      <RunningThreads environmentId={environmentId} threadsKey={key} />
    </section>
  );
}

function RunningThreads(props: {
  readonly environmentId: EnvironmentId;
  readonly threadsKey: string;
}) {
  const gt = useGT();
  const { environmentId, threadsKey: key } = props;
  if (key === "") return null;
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
