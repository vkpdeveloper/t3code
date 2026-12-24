import { useAtomValue } from "@effect/atom-react";
import { connectionStatusTitle } from "@t3tools/client-runtime/connection";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { scheduledTaskThreadMode, type ScheduledTask } from "@t3tools/contracts/scheduledTask";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { Link } from "@tanstack/react-router";
import { msg, T, useGT, useLocale, useMessages, type Msg } from "gt-react";
import { useState } from "react";

import {
  CheckIcon,
  Clock3Icon,
  InboxIcon,
  MoreHorizontalIcon,
  PencilIcon,
  PlayIcon,
  PlusIcon,
  RepeatIcon,
  Trash2Icon,
  WebhookIcon,
  XIcon,
} from "~/lib/icons";

import { requestConfirmDialog } from "../../confirmDialog";
import { isElectron } from "../../env";
import { useNowMinute } from "../../hooks/useNowMinute";
import { useClientSettings } from "../../hooks/useSettings";
import { cn } from "../../lib/utils";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import { useQuietThreadShell } from "../../state/entities";
import { environmentAtomList, environmentIdsKey } from "../../state/environmentAtomList";
import { type EnvironmentPresentation, usePrimaryEnvironmentId } from "../../state/environments";
import { formatEnvironmentQueryError } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { readEnvironmentScope } from "../../state/session";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { formatShortTimestamp } from "../../timestampFormat";
import { ConnectionStatusDot, connectionPhaseDotClassName } from "../ConnectionStatusDot";
import { EnvironmentMachineIcon } from "../EnvironmentMachineIcon";
import { EnvironmentTransportLabel } from "../settings/EnvironmentRow";
import { ScheduledRelativeLabel } from "../settings/ScheduledRelativeLabel";
import {
  ScheduledTaskEditorDialog,
  WebhookDeliveriesDialog,
} from "../settings/ScheduledTasksSettings";
import { scheduledRelativeLabel, scheduleLabel } from "../settings/scheduledTasksSettings.logic";
import { SettingsScopeProvider, useSettingsScope } from "../settings/SettingsScopeContext";
import { Button } from "../ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "../ui/empty";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuTrigger } from "../ui/menu";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { SidebarInset } from "../ui/sidebar";
import { Switch } from "../ui/switch";
import { stackedThreadToast, toastManager } from "../ui/toast";
import { WorkspaceBreadcrumb, WorkspaceBreadcrumbItem } from "../WorkspaceBreadcrumb";
import { WorkspacePageContainer } from "../WorkspacePageContainer";
import { WorkspacePageHeader } from "../WorkspacePageHeader";

// Every machine and project: this page has no scope picker, unlike Settings.
const ALL_SCOPE = {};
const ignoreScopeChange = () => {};

const DAY_MS = 24 * 60 * 60_000;
const HOUR_MS = 60 * 60_000;
/** Runs closer than this share of the track share one dot, so their labels never overlap. */
const TIMELINE_MERGE_PERCENT = 13;

const SECTION_LABEL_CLASS = "text-xs text-muted-foreground";

const automationsListAtom = environmentAtomList("web-automations-list", (environmentId) =>
  serverEnvironment.scheduledTasksLive({ environmentId, input: {} }),
);
const automationsCreatePermissionsAtom = environmentAtomList(
  "web-automations-create-permissions",
  serverEnvironment.upsertScheduledTask.permissionAtom,
);

const RUN_STATUS_LABELS: Record<ScheduledTask["lastRunStatus"], string | Msg> = {
  never: msg("Never run"),
  running: msg({ context: "scheduled task run status" })`Running`,
  succeeded: msg("Succeeded"),
  failed: msg({ context: "scheduled task run status" })`Failed`,
};

const RUN_STATUS_CLASS: Record<ScheduledTask["lastRunStatus"], string> = {
  never: "bg-accent text-muted-foreground",
  running: "bg-primary/15 text-foreground",
  succeeded: "bg-success/10 text-success-foreground",
  failed: "bg-destructive/10 text-destructive-foreground",
};

const isConnected = (environment: EnvironmentPresentation) =>
  environment.connection.phase === "connected" && environment.serverConfig !== null;

interface EditorTarget {
  readonly environmentId: EnvironmentId;
  readonly task: ScheduledTask | null;
}

export function AutomationsPage() {
  return (
    <SettingsScopeProvider search={ALL_SCOPE} onChange={ignoreScopeChange}>
      <AutomationsContent />
    </SettingsScopeProvider>
  );
}

function AutomationsContent() {
  const gt = useGT();
  const messages = useMessages();
  const { environments, connectedEnvironments } = useSettingsScope();
  const primaryId = usePrimaryEnvironmentId();
  const [editor, setEditor] = useState<EditorTarget | null>(null);

  const connectedIds = environments.filter(isConnected).map((entry) => entry.environmentId);
  const queries = useAtomValue(automationsListAtom(environmentIdsKey(connectedIds)));
  const groups = environments.map((environment) => {
    const index = connectedIds.indexOf(environment.environmentId);
    const query = index < 0 ? null : queries[index]!;
    const data = query === null ? null : AsyncResult.getOrElse(query, () => null);
    return {
      environment,
      connected: index >= 0,
      timeZone: data?.timeZone,
      tasks: data?.tasks ?? null,
      error: query?._tag === "Failure" ? formatEnvironmentQueryError(query.cause, messages) : null,
    };
  });
  const tasks = groups.flatMap((group) => group.tasks ?? []);
  const on = tasks.filter((task) => task.enabled).length;
  const paused = tasks.length - on;

  const createPermissions = useAtomValue(
    automationsCreatePermissionsAtom(
      environmentIdsKey(connectedEnvironments.map((entry) => entry.environmentId)),
    ),
  );
  const permitted = connectedEnvironments.filter((_entry, index) => createPermissions[index]);
  const creationEnvironment =
    permitted.find((entry) => entry.environmentId === primaryId) ?? permitted[0];

  return (
    <SidebarInset
      {...workspaceAreaProps("automations", 1)}
      className="h-dvh min-h-0 overflow-hidden overscroll-y-none"
    >
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden bg-background">
        <WorkspacePageHeader electron={isElectron} className="border-b border-hairline">
          <WorkspaceBreadcrumb ariaLabel={gt`Automations breadcrumb`}>
            <WorkspaceBreadcrumbItem current>
              <h1 className="truncate text-15 font-semibold">
                <T context="page title, list of scheduled and webhook tasks">Automations</T>
              </h1>
            </WorkspaceBreadcrumbItem>
          </WorkspaceBreadcrumb>
          {tasks.length > 0 ? (
            <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
              {paused > 0
                ? gt`${{ on }} on · ${{ paused }} paused`
                : gt({ context: "count of enabled automations" })`${{ on }} on`}
            </span>
          ) : null}
          <div className="min-w-0 flex-1" />
          <div className="flex items-center [-webkit-app-region:no-drag]">
            <Button
              size="sm"
              disabled={!creationEnvironment}
              onClick={() =>
                creationEnvironment &&
                setEditor({ environmentId: creationEnvironment.environmentId, task: null })
              }
            >
              <PlusIcon />
              <T>New automation</T>
            </Button>
          </div>
        </WorkspacePageHeader>

        <div className="topbar-scroll-fade scrollbar-gutter-both min-h-0 flex-1 overflow-y-auto">
          <WorkspacePageContainer width="expanded" className="gap-4 pt-4">
            {environments.length === 0 ? (
              <Empty>
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <Clock3Icon />
                  </EmptyMedia>
                  <EmptyTitle>
                    <T>No machines connected</T>
                  </EmptyTitle>
                  <EmptyDescription>
                    <T>Connect a machine to run automations on it.</T>
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            ) : (
              <>
                <UpcomingTimeline tasks={tasks} />
                {groups.map((group) => (
                  <AutomationGroup
                    key={group.environment.environmentId}
                    environment={group.environment}
                    isThisMachine={group.environment.environmentId === primaryId}
                    connected={group.connected}
                    tasks={group.tasks}
                    timeZone={group.timeZone}
                    error={group.error}
                    onEdit={(task) =>
                      setEditor({ environmentId: group.environment.environmentId, task })
                    }
                  />
                ))}
              </>
            )}
          </WorkspacePageContainer>
        </div>
      </div>
      {editor ? (
        <ScheduledTaskEditorDialog
          key={`${editor.environmentId}:${editor.task?.id ?? "new"}`}
          initialEnvironmentId={editor.environmentId}
          task={editor.task}
          onClose={() => setEditor(null)}
        />
      ) : null}
    </SidebarInset>
  );
}

interface TimelineStop {
  readonly percent: number;
  readonly at: string;
  readonly titles: ReadonlyArray<string>;
}

/** One stop per upcoming run, with runs that fall close together merged into the earliest. */
function timelineStops(tasks: ReadonlyArray<ScheduledTask>, nowMs: number): TimelineStop[] {
  const runs = tasks
    .flatMap((task) => {
      if (!task.enabled || task.nextRunAt === null || task.blockedByPolicy !== undefined) return [];
      const offset = Date.parse(task.nextRunAt) - nowMs;
      return offset >= 0 && offset <= DAY_MS
        ? [{ percent: (offset / DAY_MS) * 100, at: task.nextRunAt, title: task.title }]
        : [];
    })
    .toSorted((left, right) => left.percent - right.percent);
  const stops: Array<{ percent: number; at: string; titles: string[] }> = [];
  for (const run of runs) {
    const last = stops.at(-1);
    if (last !== undefined && run.percent - last.percent < TIMELINE_MERGE_PERCENT) {
      last.titles.push(run.title);
    } else {
      stops.push({ percent: run.percent, at: run.at, titles: [run.title] });
    }
  }
  return stops;
}

function UpcomingTimeline({ tasks }: { readonly tasks: ReadonlyArray<ScheduledTask> }) {
  const gt = useGT();
  const messages = useMessages();
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  // The minute tick moves the track; the compiler would cache a render-time Date.now().
  const nowMinute = useNowMinute();
  const nowMs = Date.parse(`${nowMinute}:00.000Z`);
  const stops = timelineStops(tasks, nowMs);
  return (
    <section className="panel-surface rounded-xl px-4 pt-3 pb-4">
      <div className={cn("flex items-center", SECTION_LABEL_CLASS)}>
        <h2>
          <T>Next 24 hours</T>
        </h2>
        <span className="ml-auto tabular-nums">
          {gt`now ${{ time: formatShortTimestamp(new Date(nowMs).toISOString(), timestampFormat) }}`}
        </span>
      </div>
      {stops.length === 0 ? (
        <p className="pt-3 text-xs text-muted-foreground/70">
          <T>Nothing is due to run.</T>
        </p>
      ) : (
        <ol className="relative mt-2 h-16">
          <li aria-hidden className="absolute inset-x-0 top-[9px] h-px bg-border" />
          <li
            aria-hidden
            className="absolute top-1 left-0 h-[11px] w-0.5 rounded-full bg-primary"
          />
          {stops.map((stop) => {
            // Labels near an end hang inward so the card never clips them.
            const align = stop.percent < 10 ? "start" : stop.percent > 90 ? "end" : "center";
            const soon = Date.parse(stop.at) - nowMs < HOUR_MS;
            return (
              <li
                key={stop.at}
                className={cn(
                  "absolute top-[5px] flex max-w-40 flex-col gap-1",
                  align === "start" && "items-start",
                  align === "center" && "-translate-x-1/2 items-center",
                  align === "end" && "-translate-x-full items-end",
                )}
                style={{ left: `${stop.percent}%` }}
              >
                <span
                  aria-hidden
                  className={cn(
                    "size-[9px] rounded-full bg-primary ring-2 ring-card",
                    align === "start" && "-translate-x-1/2",
                    align === "end" && "translate-x-1/2",
                  )}
                />
                <SharedTooltipTrigger
                  render={<span className="flex max-w-full min-w-0 items-baseline gap-1" />}
                  label={stop.titles.join("\n")}
                  className="whitespace-pre-wrap"
                >
                  <span className="min-w-0 truncate text-2xs text-secondary-label">
                    {stop.titles[0]}
                  </span>
                  {stop.titles.length > 1 ? (
                    <span className="shrink-0 text-2xs text-muted-foreground tabular-nums">
                      +{stop.titles.length - 1}
                    </span>
                  ) : null}
                </SharedTooltipTrigger>
                <span className="text-2xs text-muted-foreground/70 tabular-nums">
                  {soon
                    ? scheduledRelativeLabel(stop.at, nowMs, messages)
                    : formatShortTimestamp(stop.at, timestampFormat)}
                </span>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

function AutomationGroup({
  environment,
  isThisMachine,
  connected,
  tasks,
  timeZone,
  error,
  onEdit,
}: {
  readonly environment: EnvironmentPresentation;
  readonly isThisMachine: boolean;
  readonly connected: boolean;
  readonly tasks: ReadonlyArray<ScheduledTask> | null;
  readonly timeZone: string | undefined;
  readonly error: string | null;
  readonly onEdit: (task: ScheduledTask) => void;
}) {
  const messages = useMessages();
  const environmentId = environment.environmentId;
  // One read per machine, not per row.
  const canOperate = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(environmentId),
  );
  const status = connectionStatusTitle(environment.connection, messages);
  return (
    <section className={cn("panel-surface overflow-hidden rounded-xl", !connected && "opacity-60")}>
      <header className="flex h-10 min-w-0 items-center gap-2 px-4 text-13">
        <EnvironmentMachineIcon
          kind={resolveEnvironmentMachineKind(environment.serverConfig)}
          className="size-3.5 shrink-0 text-muted-foreground"
        />
        <h2 className="min-w-0 truncate font-semibold">{environment.label}</h2>
        <span className="min-w-0 truncate text-xs text-muted-foreground">
          {isThisMachine ? (
            <T>this machine</T>
          ) : (
            <EnvironmentTransportLabel environment={environment} />
          )}
        </span>
        <span
          className={cn(
            "ml-auto flex shrink-0 items-center gap-1.5 text-xs",
            connected ? "text-success-foreground" : "text-muted-foreground",
          )}
        >
          <ConnectionStatusDot
            dotClassName={connectionPhaseDotClassName(environment.connection.phase)}
          />
          {status}
        </span>
      </header>
      {!connected ? null : error !== null ? (
        <GroupNote tone="error">{error}</GroupNote>
      ) : tasks === null ? (
        <GroupNote>
          <T>Loading automations…</T>
        </GroupNote>
      ) : tasks.length === 0 ? (
        <GroupNote>
          <T>No automations on this machine.</T>
        </GroupNote>
      ) : (
        <ul>
          {tasks.map((task) => (
            <AutomationRow
              key={task.id}
              environmentId={environmentId}
              task={task}
              timeZone={timeZone}
              canOperate={canOperate}
              onEdit={() => onEdit(task)}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function GroupNote({
  tone,
  children,
}: {
  readonly tone?: "error";
  readonly children: React.ReactNode;
}) {
  return (
    <p
      role="status"
      className={cn(
        "border-t border-hairline px-4 py-3 text-xs",
        tone === "error" ? "text-destructive-foreground" : "text-muted-foreground/70",
      )}
    >
      {children}
    </p>
  );
}

function AutomationRow({
  environmentId,
  task,
  timeZone,
  canOperate,
  onEdit,
}: {
  readonly environmentId: EnvironmentId;
  readonly task: ScheduledTask;
  readonly timeZone: string | undefined;
  readonly canOperate: boolean;
  readonly onEdit: () => void;
}) {
  const messages = useMessages();
  const locale = useLocale();
  const gt = useGT();
  const [showingDeliveries, setShowingDeliveries] = useState(false);
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const [busy, setBusy] = useState(false);
  const isWebhook = task.schedule.type === "webhook";
  const toggle = useAtomCommand(serverEnvironment.setScheduledTaskEnabled, {
    label: "scheduled task enabled",
  });
  const run = useAtomCommand(serverEnvironment.runScheduledTaskNow, {
    label: "scheduled task run now",
  });
  const remove = useAtomCommand(serverEnvironment.deleteScheduledTask, {
    label: "scheduled task delete",
  });
  const act = async (action: "toggle" | "run" | "delete") => {
    if (busy || !readEnvironmentScope(environmentId, AuthOrchestrationOperateScope)) return;
    if (action === "delete") {
      const confirmed = await requestConfirmDialog(
        `${gt`Delete "${{ title: task.title }}"?`}\n${gt`This cannot be undone.`}`,
        { variant: "destructive", confirmLabel: gt`Delete` },
      );
      if (confirmed !== true) return;
    }
    setBusy(true);
    const result =
      action === "toggle"
        ? await toggle({ environmentId, input: { id: task.id, enabled: !task.enabled } })
        : action === "run"
          ? await run({ environmentId, input: { id: task.id } })
          : await remove({ environmentId, input: { id: task.id } });
    setBusy(false);
    if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
      toastManager.add(
        stackedThreadToast({
          type: "error",
          title: gt`Could not update scheduled task`,
          description: errorDisplayMessage(squashAtomCommandFailure(result), messages) ?? undefined,
        }),
      );
    }
  };
  const ScheduleIcon = isWebhook ? WebhookIcon : RepeatIcon;
  const StatusIcon =
    task.lastRunStatus === "succeeded" ? CheckIcon : task.lastRunStatus === "failed" ? XIcon : null;
  return (
    <li className="grid grid-cols-[auto_minmax(0,1fr)_auto_auto] items-center gap-3 border-t border-hairline px-4 py-2.5">
      <Switch
        size="sm"
        checked={task.enabled}
        disabled={busy || !canOperate}
        aria-label={gt`Enable ${{ title: task.title }}`}
        onCheckedChange={() => void act("toggle")}
      />
      <div className="min-w-0">
        <h3 className="truncate text-13 font-medium">{task.title}</h3>
        <p className="truncate text-xs text-muted-foreground">{task.prompt}</p>
        <p className="mt-0.5 flex min-w-0 items-center gap-1.5 text-2xs text-muted-foreground">
          <ScheduleIcon className="size-3 shrink-0" />
          <span className="shrink-0">
            {scheduleLabel(
              task.schedule,
              timestampFormat,
              timeZone,
              task.nextRunAt,
              messages,
              locale,
            )}
          </span>
          <span aria-hidden>·</span>
          <span
            className={cn(
              "shrink-0",
              task.enabled && task.blockedByPolicy === undefined && "text-secondary-label",
            )}
          >
            {task.blockedByPolicy !== undefined ? (
              task.blockedByPolicy
            ) : !task.enabled ? (
              gt`Paused`
            ) : isWebhook ? (
              gt`Listening`
            ) : task.nextRunAt ? (
              <T>
                Next run <ScheduledRelativeLabel value={task.nextRunAt} />
              </T>
            ) : (
              gt`Not scheduled`
            )}
          </span>
          {task.threadId !== null && scheduledTaskThreadMode(task) !== "new_thread" ? (
            <>
              <span aria-hidden>·</span>
              <AutomationThreadLink environmentId={environmentId} threadId={task.threadId} />
            </>
          ) : null}
          {task.lastRunError ? (
            <>
              <span aria-hidden>·</span>
              <SharedTooltipTrigger
                render={<span className="min-w-0 truncate text-destructive-foreground" />}
                label={task.lastRunError}
              >
                {task.lastRunError}
              </SharedTooltipTrigger>
            </>
          ) : null}
        </p>
      </div>
      <span
        className={cn(
          "inline-flex h-5 shrink-0 items-center gap-1 rounded-full px-2 text-2xs",
          RUN_STATUS_CLASS[task.lastRunStatus],
        )}
      >
        {StatusIcon === null ? null : <StatusIcon className="size-3" />}
        {messages(RUN_STATUS_LABELS[task.lastRunStatus])}
      </span>
      <Menu>
        <MenuTrigger
          render={
            <Button
              size="icon-sm"
              variant="ghost"
              disabled={busy || !canOperate}
              aria-label={gt`Actions for ${{ title: task.title }}`}
            />
          }
        >
          <MoreHorizontalIcon />
        </MenuTrigger>
        <MenuPopup align="end">
          <MenuItem onClick={onEdit}>
            <PencilIcon />
            <T>Edit</T>
          </MenuItem>
          {isWebhook ? (
            <MenuItem onClick={() => setShowingDeliveries(true)}>
              <InboxIcon />
              <T>Deliveries</T>
            </MenuItem>
          ) : (
            <MenuItem onClick={() => void act("run")}>
              <PlayIcon />
              <T>Run now</T>
            </MenuItem>
          )}
          <MenuSeparator />
          <MenuItem variant="destructive" onClick={() => void act("delete")}>
            <Trash2Icon />
            <T context="verb, delete the scheduled task">Delete</T>
          </MenuItem>
        </MenuPopup>
      </Menu>
      {showingDeliveries ? (
        <WebhookDeliveriesDialog
          environmentId={environmentId}
          task={task}
          onClose={() => setShowingDeliveries(false)}
        />
      ) : null}
    </li>
  );
}

function AutomationThreadLink({
  environmentId,
  threadId,
}: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
}) {
  const gt = useGT();
  const ref = scopeThreadRef(environmentId, threadId);
  const title = useQuietThreadShell(ref)?.title.trim();
  return (
    <Link
      to="/$environmentId/$threadId"
      params={buildThreadRouteParams(ref)}
      className="min-w-0 max-w-48 truncate text-update-foreground underline-offset-2 hover:underline"
    >
      {title || gt`Open thread`}
    </Link>
  );
}
