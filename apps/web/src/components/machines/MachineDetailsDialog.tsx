import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import {
  cleanBuildFix,
  deleteWorktreeFix,
  endProcessFix,
  isMachineAgentProcess,
  machineBytes,
  machineCacheLabel,
  type MachineFix,
  type MachineHealthLevel,
  machineHealthLabel,
  machineProblemDetail,
  machineProblemFixes,
  type MachineProblemLevel,
  machineProblemTitle,
  machineSilenceDetail,
  machineSilenceLabel,
  machineSnapshot,
  machineStateLabel,
  restartServiceFix,
  shortMachinePath,
  unitName,
} from "@t3tools/client-runtime/machine-presentation";
import { type MachineListEntry, runMachineActions } from "@t3tools/client-runtime/state/machines";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { MachineProcessGroup } from "@t3tools/contracts/machineAgent";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { type M, T, useGT, useMessages } from "gt-react";
import { type ReactNode, useEffect, useEffectEvent, useState } from "react";
import { cn } from "../../lib/utils";
import { machinesEnvironment } from "../../state/machines";
import { useEnvironmentScope } from "../../state/session";
import { useAtomCommand } from "../../state/use-atom-command";
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "../ui/alert-dialog";
import { Button } from "../ui/button";
import { Dialog, DialogHeader, DialogPanel, DialogPopup, DialogTitle } from "../ui/dialog";
import { RefreshIcon } from "../ui/refresh-icon";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { MachineFacts, MachineHistory, machineHistory, MachineLoad } from "./MachineAgentRows";
import { LEVEL_TEXT_CLASS, LevelIcon } from "./MachineLevel";

const relativeLabel = (ms: number, m: M) => formatRelativeTimeLabel(new Date(ms).toISOString(), m);

/** Every process the machine lists, once each, busiest first. */
function processGroups(entry: MachineListEntry): ReadonlyArray<MachineProcessGroup> {
  const snapshot = machineSnapshot(entry);
  const byName = new Map<string, MachineProcessGroup>();
  for (const group of [...(snapshot?.topByCpu ?? []), ...(snapshot?.topByMemory ?? [])]) {
    if (!byName.has(group.name)) byName.set(group.name, group);
  }
  return [...byName.values()];
}

function Section({
  title,
  aside,
  children,
}: {
  readonly title: string;
  readonly aside?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <section className="flex flex-col gap-2">
      <div className="flex min-h-7 items-center gap-2">
        <h3 className="flex-1 text-sm font-medium">{title}</h3>
        {aside}
      </div>
      {children}
    </section>
  );
}

function Rows({ children }: { readonly children: ReactNode }) {
  return (
    <ul className="grid grid-cols-[minmax(0,1fr)_fit-content(60%)_auto] gap-x-3 text-xs">
      {children}
    </ul>
  );
}

function Row({
  name,
  tooltip,
  detail = null,
  value,
  level = null,
  action,
}: {
  readonly name: string;
  readonly tooltip: string;
  readonly detail?: string | null;
  readonly value: string;
  readonly level?: MachineProblemLevel | null;
  /** Null keeps the column, for a row beside others that have one. */
  readonly action?: ReactNode;
}) {
  return (
    <li
      className={cn(
        "col-span-full grid min-h-8 min-w-0 items-center gap-x-3 border-t border-border/60 py-1",
        action === undefined ? "grid-cols-[minmax(0,1fr)_fit-content(60%)]" : "grid-cols-subgrid",
      )}
    >
      <div className="flex min-w-0 flex-col">
        <SharedTooltipTrigger
          render={<span className="truncate">{name}</span>}
          label={tooltip}
          className="[overflow-wrap:anywhere]"
        />
        {detail === null ? null : <span className="truncate text-muted-foreground">{detail}</span>}
      </div>
      <span
        className={cn(
          "flex items-center gap-1.5 justify-self-end text-end tabular-nums [overflow-wrap:anywhere]",
          level !== null && ["font-medium", LEVEL_TEXT_CLASS[level]],
        )}
      >
        {level === null ? null : <LevelIcon level={level} />}
        {value}
      </span>
      {action === undefined ? null : <div className="flex min-w-16 justify-end">{action}</div>}
    </li>
  );
}

function VerdictRow(props: {
  readonly level: MachineHealthLevel;
  readonly title: string;
  readonly detail: string | null;
  readonly children?: ReactNode;
}) {
  const { level } = props;
  return (
    <li className="flex min-w-0 gap-2.5 border-t border-border/60 py-3 first:border-t-0 first:pt-0 last:pb-0">
      <LevelIcon level={level} className="mt-0.5 size-4" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <p
          className={cn(
            "text-sm font-medium [overflow-wrap:anywhere]",
            level === "critical" || level === "warning"
              ? LEVEL_TEXT_CLASS[level]
              : "text-foreground",
          )}
        >
          {props.title}
        </p>
        {props.detail === null ? null : (
          <p className="text-xs text-muted-foreground [overflow-wrap:anywhere]">{props.detail}</p>
        )}
        {props.children}
      </div>
    </li>
  );
}

/** What is wrong and what can be done about it, or that nothing is. */
function Verdict(props: {
  readonly entry: MachineListEntry;
  readonly fixButton: ((fix: MachineFix) => ReactNode) | null;
}) {
  const m = useMessages();
  const { entry, fixButton } = props;
  const { health } = entry;
  return (
    <ul className="flex flex-col">
      {health.problems.map((problem) => (
        <VerdictRow
          key={problem.kind === "disk" ? `disk:${problem.mount}` : problem.kind}
          level={problem.level}
          title={machineProblemTitle(problem, m)}
          detail={machineProblemDetail(problem, m)}
        >
          {fixButton === null
            ? null
            : machineProblemFixes(problem, entry, m).map((fix) => (
                <div key={fix.key} className="flex min-w-0 items-center gap-3 text-xs">
                  <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{fix.subject}</span>
                  {fix.amount === null ? null : (
                    <span className="shrink-0 text-muted-foreground tabular-nums">
                      {fix.amount}
                    </span>
                  )}
                  {fixButton(fix)}
                </div>
              ))}
        </VerdictRow>
      ))}
      {health.problems.length > 0 ? null : health.silence === null ? (
        <VerdictRow
          level={health.level}
          title={machineHealthLabel(health.level, m)}
          detail={null}
        />
      ) : (
        <VerdictRow
          level={health.level}
          title={machineSilenceLabel(health.silence, m)}
          detail={machineSilenceDetail(health.silence, m)}
        />
      )}
    </ul>
  );
}

function MachineDetails({ entry }: { readonly entry: MachineListEntry }) {
  const gt = useGT();
  const m = useMessages();
  const { environmentId, card, health } = entry;
  const snapshot = machineSnapshot(entry);
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  // A machine relayed through another server takes actions only there, and only an agent acts.
  const id =
    entry.via === null && snapshot !== null && card !== null && card.agentVersion !== null
      ? card.id
      : null;
  const refresh = useAtomCommand(machinesEnvironment.refresh, { reportFailure: false });
  const act = useAtomCommand(machinesEnvironment.action, { reportFailure: false });
  const slow = snapshot === null ? null : (card?.slow ?? null);
  const scannedAt = slow?.worktreesScannedAt ?? null;
  // The scan time when a scan was asked for: compared with the agent's own clock, never ours.
  // Opening asks for one, since the agent's own scan is hours apart.
  const [scanFrom, setScanFrom] = useState<number | null | undefined>(
    id === null ? undefined : scannedAt,
  );
  const [confirming, setConfirming] = useState<MachineFix | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scanning = scanFrom !== undefined && scanFrom === scannedAt;

  const askToScan = () => {
    if (id === null) return;
    void refresh({ environmentId, input: { id, what: "worktrees" } }).then((result) => {
      if (AsyncResult.isFailure(result)) setScanFrom(undefined);
    });
  };
  const scan = () => {
    setScanFrom(scannedAt);
    askToScan();
  };
  const scanOnOpen = useEffectEvent(askToScan);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- The popup unmounts on close, so the agent is asked to measure once per open.
  useEffect(() => {
    scanOnOpen();
  }, []);

  const run = async (fix: MachineFix) => {
    if (id === null) return;
    setRunning(true);
    setError(null);
    const { succeeded, error: failure } = await runMachineActions(fix.actions, (action) =>
      act({ environmentId, input: { id, action } }),
    );
    setRunning(false);
    setConfirming(null);
    if (!succeeded) {
      setError(failure instanceof Error ? failure.message : gt`That did not work.`);
    } else if (
      fix.actions.some(({ type }) => type === "deleteWorktree" || type === "cleanTarget")
    ) {
      // The agent rescans after a delete; show it as scanning until the new sizes arrive.
      setScanFrom(scannedAt);
    }
  };

  const fixButton =
    canOperate && id !== null
      ? (variant: "ghost" | "outline") => (fix: MachineFix) => (
          <Button
            size="compact"
            variant={variant}
            aria-label={`${fix.label}, ${fix.subject}`}
            onClick={() => setConfirming(fix)}
          >
            {fix.label}
          </Button>
        )
      : null;
  const rowButton = fixButton?.("ghost") ?? (() => null);

  const recent = snapshot === null ? null : machineHistory(snapshot, entry.history);
  const processes = processGroups(entry);
  const worktrees = slow?.worktrees ?? [];
  const caches = slow?.caches ?? [];
  const failed = slow?.services?.failedUnits ?? [];
  const watched = slow?.services?.watched ?? [];
  const failedOnly = failed.filter((unit) => !watched.some((service) => service.unit === unit));
  const containers = slow?.containers ?? [];
  const devServers = slow?.devServers ?? [];
  const culpritLevel = (name: string) =>
    health.problems.find(
      (problem) =>
        (problem.kind === "cpu" || problem.kind === "memory") && problem.culprit?.name === name,
    )?.level ?? null;

  return (
    <>
      <DialogHeader>
        <DialogTitle>{entry.label}</DialogTitle>
      </DialogHeader>
      <DialogPanel>
        {error === null ? null : (
          <p role="alert" className="text-sm [overflow-wrap:anywhere] text-destructive-foreground">
            {error}
          </p>
        )}
        <Verdict entry={entry} fixButton={fixButton?.("outline") ?? null} />

        {snapshot === null ? null : (
          <Section title={gt({ context: "section title, how busy a computer is" })`Load`}>
            <MachineLoad snapshot={snapshot} health={health} />
          </Section>
        )}
        {snapshot === null || recent === null ? null : (
          <Section title={gt({ context: "section title, charts of recent load" })`Last hour`}>
            <MachineHistory snapshot={snapshot} health={health} recent={recent} />
          </Section>
        )}

        {processes.length > 0 ? (
          <Section title={gt`Processes`}>
            <Rows>
              {processes.map((group) => (
                <Row
                  key={group.name}
                  name={group.count > 1 ? `${group.name} ×${group.count}` : group.name}
                  tooltip={group.name}
                  value={`${Math.round(group.cpuCores * 100)}% · ${machineBytes(group.memoryBytes)}`}
                  level={culpritLevel(group.name)}
                  action={
                    isMachineAgentProcess(group.name) ? null : rowButton(endProcessFix(group, m))
                  }
                />
              ))}
            </Rows>
          </Section>
        ) : null}

        {watched.length > 0 || failedOnly.length > 0 ? (
          <Section title={gt`Services`}>
            <Rows>
              {failedOnly.map((unit) => (
                <Row
                  key={`failed:${unit}`}
                  name={unitName(unit)}
                  tooltip={unit}
                  value={machineStateLabel("failed", m)}
                  level="warning"
                  action={null}
                />
              ))}
              {watched.map((service) => (
                <Row
                  key={`${service.scope}:${service.unit}`}
                  name={unitName(service.unit)}
                  tooltip={service.unit}
                  value={machineStateLabel(service.state, m)}
                  level={
                    service.state === "failed" || service.state === "inactive" ? "warning" : null
                  }
                  action={
                    service.scope === "user" ? rowButton(restartServiceFix(service.unit, m)) : null
                  }
                />
              ))}
            </Rows>
          </Section>
        ) : null}

        {containers.length > 0 ? (
          <Section title={gt`Containers`}>
            <Rows>
              {containers.map((container) => (
                <Row
                  key={container.name}
                  name={container.name}
                  tooltip={container.name}
                  value={machineStateLabel(container.state, m)}
                  level={container.state === "restarting" ? "warning" : null}
                />
              ))}
            </Rows>
          </Section>
        ) : null}

        {devServers.length > 0 ? (
          <Section title={gt`Dev servers`}>
            <Rows>
              {devServers.map((server) => (
                <Row key={server.url} name={server.name} tooltip={server.name} value={server.url} />
              ))}
            </Rows>
          </Section>
        ) : null}

        {id === null && worktrees.length === 0 ? null : (
          <Section
            title={gt`Worktrees`}
            aside={
              <>
                <span className="text-xs text-muted-foreground">
                  {scanning
                    ? gt`Measuring…`
                    : scannedAt === null
                      ? null
                      : gt`Measured ${{ time: relativeLabel(scannedAt, m) }}`}
                </span>
                {id === null ? null : (
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={gt`Measure again`}
                    disabled={scanning}
                    onClick={scan}
                  >
                    <RefreshIcon refreshing={scanning} />
                  </Button>
                )}
              </>
            }
          >
            <Rows>
              {worktrees.length === 0 ? (
                <li className="col-span-full border-t border-border/60 py-2 text-muted-foreground">
                  {scannedAt === null ? gt`Not measured yet` : gt`No worktrees`}
                </li>
              ) : (
                worktrees.map((worktree) => (
                  <Row
                    key={worktree.path}
                    name={shortMachinePath(worktree.path)}
                    tooltip={worktree.path}
                    detail={gt`Changed ${{ time: relativeLabel(worktree.modifiedAt, m) }}`}
                    value={machineBytes(worktree.uniqueBytes)}
                    action={rowButton(deleteWorktreeFix(worktree, m))}
                  />
                ))
              )}
            </Rows>
          </Section>
        )}

        {caches.length > 0 ? (
          <Section title={gt`Caches`}>
            <Rows>
              {caches.map((cache) => (
                <Row
                  key={cache.path}
                  name={machineCacheLabel(cache, m)}
                  tooltip={cache.path}
                  value={machineBytes(cache.bytes)}
                  action={cache.kind === "cargo-target" ? rowButton(cleanBuildFix(cache, m)) : null}
                />
              ))}
            </Rows>
          </Section>
        ) : null}

        <MachineFacts entry={entry} />
      </DialogPanel>

      <AlertDialog
        open={confirming !== null}
        onOpenChange={(open) => {
          if (!open && !running) setConfirming(null);
        }}
      >
        <AlertDialogPopup>
          <AlertDialogHeader>
            <AlertDialogTitle>{confirming?.title}</AlertDialogTitle>
            {confirming?.description == null ? null : (
              <AlertDialogDescription>{confirming.description}</AlertDialogDescription>
            )}
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogClose render={<Button variant="outline" disabled={running} />}>
              <T>Cancel</T>
            </AlertDialogClose>
            <Button
              variant="destructive"
              disabled={running}
              onClick={() => {
                if (confirming !== null) void run(confirming);
              }}
            >
              {confirming?.label}
            </Button>
          </AlertDialogFooter>
        </AlertDialogPopup>
      </AlertDialog>
    </>
  );
}

/** What is wrong with one machine and what to do about it, then its load, history and contents. */
export function MachineDetailsDialog({
  open,
  onOpenChange,
  entry,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly entry: MachineListEntry;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogPopup className="max-w-xl">
        <MachineDetails entry={entry} />
      </DialogPopup>
    </Dialog>
  );
}
