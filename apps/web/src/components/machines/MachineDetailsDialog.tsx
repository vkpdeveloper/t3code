import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type {
  MachineAction,
  MachineCache,
  MachineCard,
  MachineProcessGroup,
} from "@t3tools/contracts/machineAgent";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import * as Cause from "effect/Cause";
import { type M, T, useGT, useMessages } from "gt-react";
import { type ReactNode, useEffect, useEffectEvent, useState } from "react";

import { formatBytes } from "../../lib/formatBytes";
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

interface Confirmation {
  readonly title: string;
  readonly description: string | null;
  readonly confirmLabel: string;
  readonly actions: ReadonlyArray<MachineAction>;
}

/** `project/worktree` for paths under a worktree root, the folder name otherwise. */
const shortPath = (path: string) => path.split("/").filter(Boolean).slice(-2).join("/");

const relativeLabel = (ms: number, m: M) => formatRelativeTimeLabel(new Date(ms).toISOString(), m);

/** Every process the card lists, once each, busiest first. */
function processGroups(card: MachineCard): ReadonlyArray<MachineProcessGroup> {
  const snapshot = card.snapshot;
  if (snapshot === null) return [];
  const byName = new Map<string, MachineProcessGroup>();
  for (const group of [...snapshot.topByCpu, ...snapshot.topByMemory]) {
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
      <ul className="flex flex-col text-xs">{children}</ul>
    </section>
  );
}

function Row({
  name,
  tooltip,
  detail,
  value,
  action,
}: {
  readonly name: string;
  readonly tooltip: string;
  readonly detail: string | null;
  readonly value: string;
  readonly action: ReactNode;
}) {
  return (
    <li className="flex min-h-8 min-w-0 items-center gap-3 border-t border-border/60 py-1">
      <div className="flex min-w-0 flex-1 flex-col">
        <SharedTooltipTrigger
          render={<span className="truncate">{name}</span>}
          label={tooltip}
          className="[overflow-wrap:anywhere]"
        />
        {detail === null ? null : <span className="truncate text-muted-foreground">{detail}</span>}
      </div>
      <span className="shrink-0 tabular-nums">{value}</span>
      <div className="flex w-16 shrink-0 justify-end">{action}</div>
    </li>
  );
}

function MachineDetails({
  environmentId,
  card,
}: {
  readonly environmentId: EnvironmentId;
  readonly card: MachineCard;
}) {
  const gt = useGT();
  const m = useMessages();
  const canAct = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  const refresh = useAtomCommand(machinesEnvironment.refresh, { reportFailure: false });
  const act = useAtomCommand(machinesEnvironment.action, { reportFailure: false });
  const slow = card.slow;
  const scannedAt = slow?.worktreesScannedAt ?? null;
  // The scan time when a scan was asked for: compared with the agent's own clock, never ours.
  // Opening asks for one, since the agent's own scan is hours apart.
  const [scanFrom, setScanFrom] = useState<number | null | undefined>(scannedAt);
  const [confirming, setConfirming] = useState<Confirmation | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scanning = scanFrom !== undefined && scanFrom === scannedAt;

  const askToScan = () =>
    refresh({ environmentId, input: { id: card.id, what: "worktrees" } }).then((result) => {
      if (AsyncResult.isFailure(result)) setScanFrom(undefined);
    });
  const scan = () => {
    setScanFrom(scannedAt);
    void askToScan();
  };
  const scanOnOpen = useEffectEvent(() => void askToScan());
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- The popup unmounts on close, so the agent is asked to measure once per open.
  useEffect(() => {
    scanOnOpen();
  }, []);

  const run = async (confirmation: Confirmation) => {
    setRunning(true);
    setError(null);
    let failure: string | null = null;
    let succeeded = 0;
    for (const action of confirmation.actions) {
      const result = await act({ environmentId, input: { id: card.id, action } });
      if (AsyncResult.isSuccess(result)) {
        succeeded += 1;
      } else if (AsyncResult.isFailure(result) && failure === null) {
        const cause = Cause.findErrorOption(result.cause);
        failure = cause._tag === "Some" ? cause.value.message : gt`That did not work.`;
      }
    }
    setRunning(false);
    setConfirming(null);
    // A group's processes can exit on their own; that is only an error when none was ended.
    if (succeeded === 0) setError(failure);
    if (
      succeeded > 0 &&
      confirmation.actions.some(
        (action) => action.type === "deleteWorktree" || action.type === "cleanTarget",
      )
    ) {
      // The agent rescans after a delete; show it as scanning until the new sizes arrive.
      setScanFrom(scannedAt);
    }
  };

  const worktrees = slow?.worktrees ?? [];
  const caches = slow?.caches ?? [];
  const processes = processGroups(card);
  const services = (slow?.services?.watched ?? []).filter((service) => service.scope === "user");
  const cacheLabel = (cache: MachineCache) =>
    cache.kind === "cargo-target"
      ? gt`Cargo build in ${{ name: shortPath(cache.path.replace(/\/target$/, "")) }}`
      : {
          bun: "Bun",
          pnpm: "pnpm",
          npm: "npm",
          "cargo-registry": gt`Cargo registry`,
          playwright: "Playwright",
        }[cache.kind];

  const actionButton = (label: string, confirmation: Confirmation) =>
    canAct ? (
      <Button size="compact" variant="ghost" onClick={() => setConfirming(confirmation)}>
        {label}
      </Button>
    ) : null;

  return (
    <>
      <DialogHeader>
        <DialogTitle>{card.label}</DialogTitle>
      </DialogHeader>
      <DialogPanel>
        {error === null ? null : (
          <p className="text-sm [overflow-wrap:anywhere] text-destructive-foreground">{error}</p>
        )}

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
              <Button
                size="icon-xs"
                variant="ghost"
                aria-label={gt`Measure again`}
                disabled={scanning || card.status !== "online"}
                onClick={scan}
              >
                <RefreshIcon refreshing={scanning} />
              </Button>
            </>
          }
        >
          {worktrees.length === 0 ? (
            <li className="border-t border-border/60 py-2 text-muted-foreground">
              {scannedAt === null ? gt`Not measured yet` : gt`No worktrees`}
            </li>
          ) : (
            worktrees.map((worktree) => (
              <Row
                key={worktree.path}
                name={shortPath(worktree.path)}
                tooltip={worktree.path}
                detail={gt`Changed ${{ time: relativeLabel(worktree.modifiedAt, m) }}`}
                value={
                  worktree.uniqueBytes === worktree.totalBytes
                    ? formatBytes(worktree.totalBytes)
                    : gt`${{ unique: formatBytes(worktree.uniqueBytes) }} of ${{ total: formatBytes(worktree.totalBytes) }}`
                }
                action={actionButton(gt({ context: "button, deletes a git worktree" })`Delete`, {
                  title: gt`Delete ${{ name: shortPath(worktree.path) }}?`,
                  description: gt`Git keeps the branch and refuses if there are uncommitted changes.`,
                  confirmLabel: gt({ context: "button, deletes a git worktree" })`Delete`,
                  actions: [{ type: "deleteWorktree", path: worktree.path }],
                })}
              />
            ))
          )}
        </Section>

        {caches.length > 0 ? (
          <Section title={gt`Caches`}>
            {caches.map((cache) => (
              <Row
                key={cache.path}
                name={cacheLabel(cache)}
                tooltip={cache.path}
                detail={null}
                value={formatBytes(cache.bytes)}
                action={
                  cache.kind === "cargo-target"
                    ? actionButton(gt({ context: "button, deletes a build folder" })`Clean`, {
                        title: gt`Clean ${{ name: cacheLabel(cache) }}?`,
                        description: gt`The next build there starts from scratch.`,
                        confirmLabel: gt({ context: "button, deletes a build folder" })`Clean`,
                        actions: [{ type: "cleanTarget", path: cache.path }],
                      })
                    : null
                }
              />
            ))}
          </Section>
        ) : null}

        {processes.length > 0 ? (
          <Section title={gt`Processes`}>
            {processes.map((group) => (
              <Row
                key={group.name}
                name={group.count > 1 ? `${group.name} ×${group.count}` : group.name}
                tooltip={group.name}
                detail={null}
                value={`${Math.round(group.cpuCores * 100)}% · ${formatBytes(group.memoryBytes)}`}
                action={
                  // Linux cuts process names to 15 characters.
                  group.name.startsWith("t3-machine-agen")
                    ? null
                    : actionButton(gt({ context: "button, ends a running process" })`End`, {
                        title: gt`End ${{ name: group.name }}?`,
                        description:
                          group.count > 1
                            ? gt`Asks all ${{ count: group.processes.length }} processes to quit. Unsaved work in them is lost.`
                            : gt`Asks it to quit. Unsaved work in it is lost.`,
                        confirmLabel: gt({ context: "button, ends a running process" })`End`,
                        actions: group.processes.map((process) => ({
                          type: "killProcess" as const,
                          pid: process.pid,
                          startTimeMs: process.startTimeMs,
                        })),
                      })
                }
              />
            ))}
          </Section>
        ) : null}

        {services.length > 0 ? (
          <Section title={gt`Services`}>
            {services.map((service) => (
              <Row
                key={service.unit}
                name={service.unit.replace(/\.service$/, "")}
                tooltip={service.unit}
                detail={null}
                value={service.state}
                action={actionButton(
                  gt({ context: "button, restarts a background service" })`Restart`,
                  {
                    title: gt`Restart ${{ name: service.unit.replace(/\.service$/, "") }}?`,
                    description: null,
                    confirmLabel: gt({ context: "button, restarts a background service" })`Restart`,
                    actions: [{ type: "restartService", unit: service.unit }],
                  },
                )}
              />
            ))}
          </Section>
        ) : null}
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
              {confirming?.confirmLabel}
            </Button>
          </AlertDialogFooter>
        </AlertDialogPopup>
      </AlertDialog>
    </>
  );
}

/** Worktree and cache sizes, processes and services for one agent card, with the actions on them. */
export function MachineDetailsDialog({
  open,
  onOpenChange,
  environmentId,
  card,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly environmentId: EnvironmentId;
  readonly card: MachineCard;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogPopup className="max-w-xl">
        <MachineDetails environmentId={environmentId} card={card} />
      </DialogPopup>
    </Dialog>
  );
}
