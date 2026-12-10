import {
  boundIssueTrackerScopes,
  issueTrackerBindInput,
  issueTrackerBindingFor,
  issueTrackerBindings,
} from "@t3tools/client-runtime/state/issue-trackers";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import {
  IssueTrackerKind,
  type EnvironmentId,
  type IssueListEntry,
  type IssueState,
  type IssueTrackerConnection,
  type ProjectId,
} from "@t3tools/contracts";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { msg, T, useGT, Var } from "gt-react";
import { CalendarIcon, ChevronDownIcon, Link2Icon, XIcon } from "lucide-react";
import { useState, type ReactNode } from "react";

import { IssueDetailPanel } from "~/components/issue/IssueDetailPanel";
import {
  IssuePriorityLabel,
  issueDayRange,
  issueStatePresentation,
} from "~/components/issue/issuePresentation";
import { PullRequestMarkdownPanelContext } from "~/components/pullRequest/PullRequestMarkdown";
import {
  PullRequestActorAvatar,
  PullRequestLabelChip,
} from "~/components/pullRequest/pullRequestPresentation";
import { readableFailure } from "~/components/pullRequest/pullRequestDetail.logic";
import { WorkspaceBreadcrumb, WorkspaceBreadcrumbItem } from "~/components/WorkspaceBreadcrumb";
import { WorkspacePageHeader } from "~/components/WorkspacePageHeader";
import { PlaneIcon } from "~/components/Icons";
import { Button } from "~/components/ui/button";
import {
  Menu,
  MenuCheckboxItem,
  MenuGroup,
  MenuGroupLabel,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "~/components/ui/menu";
import { RefreshIcon } from "~/components/ui/refresh-icon";
import { SidebarInset } from "~/components/ui/sidebar";
import { toastManager } from "~/components/ui/toast";
import { isElectron } from "~/env";
import { m } from "~/i18n/messages";
import { cn } from "~/lib/utils";
import { workspaceAreaProps } from "~/lib/workspaceFocus";
import { ISSUES_PANEL_REF } from "~/rightPanelStore";
import { useProjects } from "~/state/entities";
import { useEnvironments, usePrimaryEnvironmentId } from "~/state/environments";
import { issueTrackerEnvironment } from "~/state/issueTrackers";
import { issueEnvironment, refreshIssueLists, useIssueList } from "~/state/issues";
import { useEnvironmentQuery } from "~/state/query";
import { useAtomCommand } from "~/state/use-atom-command";

import { tasksSearchFromUrl, type TasksSearch } from "./tasksSearch";

const PLANE = IssueTrackerKind.make("plane");
const PLANE_HOST = "plane.so";
/** Rows read per state category: every open task, and the latest finished ones. */
const OPEN_LIMIT = 200;
const CLOSED_LIMIT = 50;
const DRAG_TYPE = "application/x-t3-task";

/** Columns in workflow order; without the tracker's list, the states the tasks are in. */
function boardColumns(
  states: ReadonlyArray<IssueState> | undefined,
  entries: ReadonlyArray<IssueListEntry>,
) {
  if (states !== undefined && states.length > 0) return states;
  const seen = new Map<string, IssueState>();
  for (const entry of entries) seen.set(entry.state.name, entry.state);
  return [...seen.values()].toSorted(
    (a, b) => Number(a.category === "closed") - Number(b.category === "closed"),
  );
}

export function TasksPage() {
  const gt = useGT();
  const search = useSearch({ from: "/_chat/tasks" });
  const navigate = useNavigate();
  const updateSearch = (patch: Partial<Record<keyof TasksSearch, string | undefined>>) =>
    void navigate({
      to: "/tasks",
      search: tasksSearchFromUrl({ ...search, ...patch }),
      replace: true,
    });

  const { environments } = useEnvironments();
  const primaryId = usePrimaryEnvironmentId();
  const capable = environments.filter(
    (environment) => environment.serverConfig?.environment.capabilities.issues === true,
  );
  const environment =
    capable.find((candidate) => candidate.environmentId === search.env) ??
    capable.find((candidate) => candidate.environmentId === primaryId) ??
    capable[0] ??
    null;
  const environmentId = environment?.environmentId ?? null;

  const connections = useEnvironmentQuery(
    environmentId === null
      ? null
      : issueTrackerEnvironment.connections({ environmentId, input: {} }),
  );
  const list = connections.data;
  const accounts = [...(list?.trackers ?? []), ...(list?.accounts ?? [])].filter(
    (connection) => connection.tracker === PLANE && connection.account !== null,
  );
  const account =
    accounts.find((candidate) => (candidate.accountId ?? "") === (search.account ?? "")) ??
    accounts[0] ??
    null;
  const bindings = issueTrackerBindings(list);
  const projects = useProjects()
    .filter((project) => project.environmentId === environmentId && project.isScratch !== true)
    .toSorted((a, b) => a.title.localeCompare(b.title));
  const boundScopes = (projectId: ProjectId) =>
    account === null ? [] : boundIssueTrackerScopes(account, bindings[projectId]);
  const scopes = account?.scopes ?? [];
  const scope =
    scopes.find((candidate) => candidate.key === search.project) ??
    scopes.find((candidate) => projects.some((p) => boundScopes(p.id).includes(candidate.key))) ??
    scopes[0] ??
    null;
  const linked =
    scope === null ? [] : projects.filter((project) => boundScopes(project.id).includes(scope.key));
  // Any linked project reads the board; they all reach the same Plane project.
  const reader = linked[0] ?? null;

  const issues = useIssueList(
    environmentId === null || reader === null
      ? []
      : [
          {
            environmentId,
            input: { state: "open", projectId: reader.id, host: PLANE_HOST, limit: OPEN_LIMIT },
          },
          {
            environmentId,
            input: { state: "closed", projectId: reader.id, host: PLANE_HOST, limit: CLOSED_LIMIT },
          },
        ],
  );
  const candidates = useEnvironmentQuery(
    environmentId === null || reader === null || scope === null
      ? null
      : issueEnvironment.candidates({
          environmentId,
          input: { projectId: reader.id, tracker: PLANE, host: PLANE_HOST, scope: scope.key },
        }),
  );

  const entries = new Map<string, IssueListEntry>();
  // Each answer is all open or all closed; one with more pages caps its columns' counts.
  const capped = new Set<IssueState["category"]>();
  for (const [, answer] of issues.answers) {
    const more = Object.keys(answer.nextCursors).length > 0;
    for (const entry of answer.entries) {
      if (entry.tracker !== PLANE || entry.scope !== scope?.key) continue;
      entries.set(entry.key, entry);
      if (more) capped.add(entry.state.category);
    }
  }
  const tasks = [...entries.values()];
  // A project Plane refused (a rate limit, say) still answers, with the reason in `errors`.
  const listError =
    issues.error ??
    issues.answers
      .flatMap(([, answer]) => answer.errors)
      .find((error) => error.projectId === reader?.id)?.message ??
    null;
  const columns = boardColumns(candidates.data?.states, tasks);
  const selected = search.task === undefined ? null : (entries.get(search.task) ?? null);

  const setState = useAtomCommand(issueEnvironment.setState, { reportFailure: false });
  const [moving, setMoving] = useState<string | null>(null);
  const moveTask = async (entry: IssueListEntry, state: string) => {
    if (environmentId === null || entry.state.name === state || moving !== null) return;
    setMoving(entry.key);
    const result = await setState({
      environmentId,
      input: {
        projectId: entry.projectId,
        tracker: entry.tracker,
        host: entry.host,
        scope: entry.scope,
        key: entry.key,
        state,
      },
    });
    setMoving(null);
    if (result._tag === "Failure") {
      toastManager.add({
        type: "error",
        title: m(msg("The task could not be moved")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          m(msg("The tracker refused it.")),
        ),
      });
      return;
    }
    refreshIssueLists(environmentId);
  };

  const body = (() => {
    if (environmentId === null) {
      return (
        <TasksMessage>
          <T>No connected server can read tasks.</T>
        </TasksMessage>
      );
    }
    if (list === null) {
      return connections.error !== null ? (
        <TasksMessage>{connections.error}</TasksMessage>
      ) : (
        <TasksMessage>
          <T>Loading…</T>
        </TasksMessage>
      );
    }
    if (account === null) {
      return (
        <TasksMessage>
          <PlaneIcon aria-hidden className="size-6 text-muted-foreground" />
          <span>
            <T>Connect Plane with an API key to see your tasks here.</T>
          </span>
          <Button
            size="sm"
            variant="outline"
            onClick={() => void navigate({ to: "/settings/source-control" })}
          >
            <T>Connect Plane</T>
          </Button>
        </TasksMessage>
      );
    }
    if (scope === null) {
      return (
        <TasksMessage>
          <T>This Plane account has no projects yet.</T>
        </TasksMessage>
      );
    }
    if (reader === null) {
      return (
        <TasksMessage>
          <span>
            <T>
              Link a project to{" "}
              <strong>
                <Var>{scope.name}</Var>
              </strong>{" "}
              to see its tasks.
            </T>
          </span>
          <LinkedProjectsMenu
            environmentId={environmentId}
            account={account}
            scope={scope.key}
            projects={projects}
            bindings={bindings}
          />
        </TasksMessage>
      );
    }
    if (tasks.length === 0 && issues.isPending) {
      return (
        <TasksMessage>
          <T>Loading…</T>
        </TasksMessage>
      );
    }
    return (
      <div className="flex min-h-0 flex-1 snap-x scroll-px-4 gap-3 overflow-x-auto px-4 pt-3 pb-4 max-sm:snap-mandatory">
        {columns.map((state) => (
          <BoardColumn
            key={state.name}
            state={state}
            tasks={tasks.filter((task) => task.state.name === state.name)}
            capped={capped.has(state.category)}
            selectedKey={selected?.key ?? search.task ?? null}
            movingKey={moving}
            onOpen={(task) => updateSearch({ task: task.key })}
            onDrop={(key) => {
              const task = entries.get(key);
              if (task !== undefined) void moveTask(task, state.name);
            }}
          />
        ))}
      </div>
    );
  })();

  const panelOpen = search.task !== undefined && reader !== null && scope !== null;

  return (
    <SidebarInset
      {...workspaceAreaProps("tasks", 1)}
      className="h-dvh min-h-0 overflow-hidden overscroll-y-none"
    >
      <div className="relative flex min-h-0 flex-1">
        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background">
          <WorkspacePageHeader
            electron={isElectron}
            reserveNativeControls={!panelOpen}
            className="border-b border-border"
          >
            <WorkspaceBreadcrumb ariaLabel={gt`Tasks breadcrumb`}>
              <WorkspaceBreadcrumbItem current>
                <h1 className="truncate">
                  <T context="page title, a board of Plane work items">Tasks</T>
                </h1>
              </WorkspaceBreadcrumbItem>
            </WorkspaceBreadcrumb>
            <div className="min-w-0 flex-1" />
            {reader !== null ? (
              <div className="flex items-center [-webkit-app-region:no-drag]">
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-label={gt`Refresh tasks`}
                  disabled={issues.isPending}
                  onClick={() => {
                    issues.refresh();
                    candidates.refresh();
                  }}
                >
                  <RefreshIcon size="md" refreshing={issues.isPending} />
                </Button>
              </div>
            ) : null}
          </WorkspacePageHeader>

          {environmentId !== null && (account !== null || capable.length > 1) ? (
            <div className="flex flex-wrap items-center gap-2 border-b border-border px-4 py-2">
              {capable.length > 1 ? (
                <Picker
                  label={gt`Server`}
                  value={environmentId}
                  options={capable.map((candidate) => ({
                    value: candidate.environmentId,
                    label: candidate.label,
                  }))}
                  onChange={(env) =>
                    updateSearch({ env, account: undefined, project: undefined, task: undefined })
                  }
                />
              ) : null}
              {account !== null && accounts.length > 1 ? (
                <Picker
                  label={gt`Plane account`}
                  value={account.accountId ?? ""}
                  options={accounts.map((candidate) => ({
                    value: candidate.accountId ?? "",
                    label:
                      candidate.workspace === undefined
                        ? (candidate.account ?? "")
                        : `${candidate.workspace} · ${candidate.account ?? ""}`,
                  }))}
                  onChange={(value) =>
                    updateSearch({
                      account: value || undefined,
                      project: undefined,
                      task: undefined,
                    })
                  }
                />
              ) : null}
              {scope !== null ? (
                <Picker
                  label={gt`Plane project`}
                  icon={<PlaneIcon aria-hidden className="size-3.5" />}
                  value={scope.key}
                  options={scopes.map((candidate) => ({
                    value: candidate.key,
                    label: candidate.name,
                  }))}
                  onChange={(project) => updateSearch({ project, task: undefined })}
                />
              ) : null}
              {account !== null && scope !== null && reader !== null ? (
                <LinkedProjectsMenu
                  environmentId={environmentId}
                  account={account}
                  scope={scope.key}
                  projects={projects}
                  bindings={bindings}
                />
              ) : null}
              {listError !== null ? (
                <span className="min-w-0 truncate text-xs text-destructive">{listError}</span>
              ) : null}
            </div>
          ) : null}

          {body}
        </div>

        {panelOpen && environmentId !== null ? (
          <aside
            className="flex w-full shrink-0 flex-col border-l border-border bg-background max-md:fixed max-md:inset-0 max-md:z-40 md:w-[min(44rem,50%)]"
            aria-label={gt`Task`}
          >
            <div className="flex h-10 shrink-0 items-center gap-2 border-b border-border px-3 [-webkit-app-region:no-drag]">
              <PlaneIcon aria-hidden className="size-3.5 text-muted-foreground" />
              <span className="min-w-0 flex-1 truncate text-sm font-medium">{scope.name}</span>
              <Button
                size="icon-xs"
                variant="ghost"
                aria-label={gt`Close task`}
                onClick={() => updateSearch({ task: undefined })}
              >
                <XIcon />
              </Button>
            </div>
            <div className="min-h-0 flex-1">
              <PullRequestMarkdownPanelContext value={ISSUES_PANEL_REF}>
                <IssueDetailPanel
                  key={`${environmentId}:${search.task}`}
                  environmentId={environmentId}
                  listEntry={selected}
                  reference={{
                    projectId: reader.id,
                    tracker: PLANE,
                    host: PLANE_HOST,
                    scope: scope.key,
                    key: search.task,
                  }}
                />
              </PullRequestMarkdownPanelContext>
            </div>
          </aside>
        ) : null}
      </div>
    </SidebarInset>
  );
}

function TasksMessage({ children }: { children: ReactNode }) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center text-sm text-muted-foreground">
      {children}
    </div>
  );
}

function Picker({
  label,
  icon,
  value,
  options,
  onChange,
}: {
  label: string;
  icon?: ReactNode;
  value: string;
  options: ReadonlyArray<{ readonly value: string; readonly label: string }>;
  onChange: (value: string) => void;
}) {
  const current = options.find((option) => option.value === value);
  return (
    <Menu>
      <MenuTrigger
        aria-label={`${label}: ${current?.label ?? ""}`}
        render={<Button size="sm" variant="outline" className="max-w-64" />}
      >
        {icon}
        <span className="min-w-0 truncate">{current?.label ?? label}</span>
        <ChevronDownIcon aria-hidden className="size-3.5 opacity-60" />
      </MenuTrigger>
      <MenuPopup align="start" className="max-h-80">
        <MenuGroup>
          <MenuGroupLabel>{label}</MenuGroupLabel>
          <MenuRadioGroup value={value} onValueChange={(next) => onChange(String(next))}>
            {options.map((option) => (
              <MenuRadioItem key={option.value} value={option.value}>
                <span className="min-w-0 truncate">{option.label}</span>
              </MenuRadioItem>
            ))}
          </MenuRadioGroup>
        </MenuGroup>
      </MenuPopup>
    </Menu>
  );
}

/**
 * Which T3 projects read this Plane project. One Plane project can feed several T3 projects, and
 * a T3 project can read several Plane projects of the same account.
 */
function LinkedProjectsMenu({
  environmentId,
  account,
  scope,
  projects,
  bindings,
}: {
  environmentId: EnvironmentId;
  account: IssueTrackerConnection;
  scope: string;
  projects: ReadonlyArray<{ readonly id: ProjectId; readonly title: string }>;
  bindings: ReturnType<typeof issueTrackerBindings>;
}) {
  const gt = useGT();
  const bind = useAtomCommand(issueTrackerEnvironment.bindProject, { reportFailure: false });
  const [pending, setPending] = useState(false);
  // A bind replaces the project's whole binding, and the refreshed list lands a round trip later:
  // until it does, what was written stands in for the stale scopes it was written over.
  const [written, setWritten] = useState<
    Partial<Record<ProjectId, { readonly over: string; readonly scopes: ReadonlyArray<string> }>>
  >({});
  const scopesOf = (projectId: ProjectId) => {
    const listed = boundIssueTrackerScopes(account, bindings[projectId]);
    const write = written[projectId];
    return write !== undefined && write.over === JSON.stringify(listed) ? write.scopes : listed;
  };
  const linkedCount = projects.filter((project) => scopesOf(project.id).includes(scope)).length;

  const toggle = async (projectId: ProjectId, link: boolean) => {
    if (pending) return;
    const current = scopesOf(projectId);
    const next = link ? [...current, scope] : current.filter((key) => key !== scope);
    setPending(true);
    const result = await bind({
      environmentId,
      input: issueTrackerBindInput(
        projectId,
        account,
        issueTrackerBindingFor(account, current, next),
      ),
    });
    setPending(false);
    if (result._tag === "Failure") {
      toastManager.add({
        type: "error",
        title: m(msg("The project could not be linked")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          m(msg("The server refused it.")),
        ),
      });
      return;
    }
    const over = JSON.stringify(boundIssueTrackerScopes(account, bindings[projectId]));
    setWritten((all) => ({ ...all, [projectId]: { over, scopes: next } }));
    refreshIssueLists(environmentId);
  };

  return (
    <Menu>
      <MenuTrigger
        aria-label={gt`Linked projects`}
        render={<Button size="sm" variant="outline" disabled={pending} />}
      >
        <Link2Icon aria-hidden className="size-3.5" />
        {linkedCount === 0 ? gt`Link a project` : gt`${{ count: linkedCount }} linked`}
        <ChevronDownIcon aria-hidden className="size-3.5 opacity-60" />
      </MenuTrigger>
      <MenuPopup align="start" className="max-h-80">
        <MenuGroup>
          <MenuGroupLabel>{gt`Projects that show these tasks`}</MenuGroupLabel>
          {projects.map((project) => {
            const binding = bindings[project.id];
            const checked = scopesOf(project.id).includes(scope);
            // A project reads one tracker account; another one's binding is changed in Settings.
            const elsewhere =
              binding !== undefined &&
              (binding.tracker !== account.tracker || binding.accountId !== account.accountId);
            return (
              <MenuCheckboxItem
                key={project.id}
                checked={checked}
                disabled={elsewhere}
                closeOnClick={false}
                onCheckedChange={(next) => void toggle(project.id, next)}
              >
                <span className="min-w-0 truncate">{project.title}</span>
              </MenuCheckboxItem>
            );
          })}
        </MenuGroup>
      </MenuPopup>
    </Menu>
  );
}

function BoardColumn({
  state,
  tasks,
  capped,
  selectedKey,
  movingKey,
  onOpen,
  onDrop,
}: {
  state: IssueState;
  tasks: ReadonlyArray<IssueListEntry>;
  /** Only the newest tasks of this column were read. */
  capped: boolean;
  selectedKey: string | null;
  movingKey: string | null;
  onOpen: (task: IssueListEntry) => void;
  onDrop: (key: string) => void;
}) {
  const [dropping, setDropping] = useState(false);
  const presentation = issueStatePresentation(state);
  return (
    <section
      className={cn(
        "flex min-h-0 w-72 shrink-0 snap-start flex-col rounded-xl bg-muted/40 max-sm:w-[85vw]",
        dropping && "ring-2 ring-ring/40",
      )}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes(DRAG_TYPE)) return;
        event.preventDefault();
        setDropping(true);
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false);
      }}
      onDrop={(event) => {
        setDropping(false);
        const key = event.dataTransfer.getData(DRAG_TYPE);
        if (key) onDrop(key);
      }}
    >
      <h2 className="flex shrink-0 items-center gap-2 px-3 py-2.5 text-sm font-medium">
        {state.color === undefined ? (
          <presentation.Icon
            aria-hidden
            className={cn("size-3.5 shrink-0", presentation.toneClassName)}
          />
        ) : (
          <span
            aria-hidden
            className="size-2.5 shrink-0 rounded-full"
            style={{ backgroundColor: state.color }}
          />
        )}
        <span className="min-w-0 truncate">{state.name}</span>
        <span className="text-muted-foreground tabular-nums">
          {tasks.length}
          {capped && tasks.length > 0 ? "+" : null}
        </span>
      </h2>
      <ol className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto px-2 pb-2">
        {tasks.map((task) => (
          <li key={task.key}>
            <TaskCard
              task={task}
              selected={task.key === selectedKey}
              moving={task.key === movingKey}
              onOpen={() => onOpen(task)}
            />
          </li>
        ))}
      </ol>
    </section>
  );
}

function TaskCard({
  task,
  selected,
  moving,
  onOpen,
}: {
  task: IssueListEntry;
  selected: boolean;
  moving: boolean;
  onOpen: () => void;
}) {
  const days = issueDayRange(task.startDate, task.dueDate);
  return (
    <button
      type="button"
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData(DRAG_TYPE, task.key);
        event.dataTransfer.effectAllowed = "move";
      }}
      onClick={onOpen}
      aria-pressed={selected}
      className={cn(
        "flex w-full flex-col gap-2 rounded-lg border border-border bg-card p-3 text-left shadow-xs/5 outline-none transition-colors hover:border-ring/40 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
        selected && "border-ring/60 bg-accent/40",
        moving && "opacity-50",
      )}
    >
      <span className="font-mono text-xs text-muted-foreground">{task.displayKey}</span>
      <span className="line-clamp-3 text-sm font-medium leading-snug">{task.title}</span>
      {task.priority !== undefined ||
      days !== null ||
      task.labels.length > 0 ||
      task.assignees.length > 0 ? (
        <span className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
          {task.priority === undefined ? null : <IssuePriorityLabel priority={task.priority} />}
          {days === null ? null : (
            <span className="inline-flex items-center gap-1">
              <CalendarIcon aria-hidden className="size-3.5" />
              {days}
            </span>
          )}
          {task.labels.map((label) => (
            <PullRequestLabelChip key={label.name} label={label} className="max-w-32" />
          ))}
          {task.assignees.length > 0 ? (
            <span className="ml-auto flex items-center -space-x-1">
              {task.assignees.slice(0, 4).map((actor) => (
                <PullRequestActorAvatar
                  key={actor.login}
                  actor={actor}
                  className="size-5 ring-2 ring-card"
                />
              ))}
            </span>
          ) : null}
        </span>
      ) : null}
    </button>
  );
}
