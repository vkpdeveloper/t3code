import {
  boundIssueTrackerScopes,
  issueTrackerBindInput,
  issueTrackerBindingFor,
  issueTrackerBindings,
} from "@t3tools/client-runtime/state/issue-trackers";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import {
  groupIconFallbacks,
  pickableProjectGroups,
} from "@t3tools/client-runtime/state/project-grouping";
import { useAtomValue } from "@effect/atom-react";
import { scopeProjectRef } from "@t3tools/client-runtime/environment";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ProjectId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { ContextMenuItem } from "@t3tools/contracts/ipc";
import {
  IssueTrackerKind,
  type IssueListEntry,
  type IssueState,
  type IssueTrackerConnection,
  type IssueTrackerConnectionList,
  type IssuePriority,
} from "@t3tools/contracts/issue";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { msg, T, useGT, useMessages, Var } from "gt-react";
import {
  CalendarIcon,
  CheckIcon,
  ChevronDownIcon,
  CircleCheckIcon,
  EllipsisIcon,
  ExternalLinkIcon,
  FlagIcon,
  Link2Icon,
  ListFilterIcon,
  MagicWandIcon,
  MessageSquareIcon,
  XIcon,
} from "~/lib/icons";
import { useState, type MouseEvent, type ReactNode } from "react";

import { contextMenuSourceOf } from "~/contextMenuSource";
import { useNewThreadHandler } from "~/hooks/useHandleNewThread";
import { linkIssueOnFirstSend } from "~/components/issue/pendingThreadIssueLinks";

import { IssueDetailPanel } from "~/components/issue/IssueDetailPanel";
import { issueDayRange, issueStatePresentation } from "~/components/issue/issuePresentation";
import { PullRequestMarkdownPanelContext } from "~/components/pullRequest/PullRequestMarkdown";
import {
  PullRequestActorAvatar,
  PullRequestLabelChip,
} from "~/components/pullRequest/pullRequestPresentation";
import { readableFailure } from "~/components/pullRequest/pullRequestDetail.logic";
import { WorkspacePageHeader } from "~/components/WorkspacePageHeader";
import { PlaneIcon } from "~/components/Icons";
import { Button } from "~/components/ui/button";
import {
  Combobox,
  ComboboxEmpty,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
  ComboboxSearchInput,
  ComboboxTrigger,
} from "~/components/ui/combobox";
import { useSortedProjectGroups } from "~/components/CommandPaletteLookups";
import type { SidebarProjectSnapshot } from "~/sidebarProjectGrouping";
import { ProjectFavicon } from "~/components/ProjectFavicon";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuSub,
  MenuSubPopup,
  MenuSubTrigger,
  MenuTrigger,
} from "~/components/ui/menu";
import { RefreshIcon } from "~/components/ui/refresh-icon";
import { SidebarInset } from "~/components/ui/sidebar";
import { toastManager } from "~/components/ui/toast";
import { isElectron } from "~/env";
import { readLocalApi } from "~/localApi";
import { cn } from "~/lib/utils";
import { workspaceAreaProps } from "~/lib/workspaceFocus";
import { ISSUES_PANEL_REF } from "~/rightPanelStore";
import { buildThreadRouteParams } from "~/threadRoutes";
import { useProjects, useQuietThreadShells } from "~/state/entities";
import { useEnvironments, usePrimaryEnvironmentId } from "~/state/environments";
import { environmentIdsKey } from "~/state/environmentAtomList";
import { issueTrackerConnectionListsAtom, issueTrackerEnvironment } from "~/state/issueTrackers";
import { issueEnvironment, refreshIssueLists, useIssueList } from "~/state/issues";
import { useIssueStateOf, useMoveIssue } from "~/state/issueMoves";
import { useEnvironmentQuery } from "~/state/query";
import { useEnvironmentScope } from "~/state/session";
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
  const m = useMessages();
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
  const accounts = planeAccounts(list);
  const account =
    accounts.find((candidate) => (candidate.accountId ?? "") === (search.account ?? "")) ??
    accounts[0] ??
    null;
  const bindings = issueTrackerBindings(list);
  const environmentProjects = useProjects().filter(
    (project) => project.environmentId === environmentId,
  );
  const projects = environmentProjects
    .filter((project) => project.isScratch !== true)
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
  // Linking is optional: without one, a project with no Plane binding (the No project first)
  // carries the reads, and the account named on each read serves them.
  const reader =
    linked[0] ??
    environmentProjects
      .toSorted((a, b) => Number(b.isScratch === true) - Number(a.isScratch === true))
      .find((project) => bindings[project.id]?.tracker !== PLANE) ??
    null;
  const from =
    reader === null || scope === null || account === null
      ? null
      : {
          projectId: reader.id,
          tracker: PLANE,
          host: PLANE_HOST,
          scope: scope.key,
          ...(account.accountId === undefined ? {} : { accountId: account.accountId }),
        };

  const mine = search.mine === "1";
  const involvement = mine ? ({ involvement: "assigned" } as const) : {};
  const issues = useIssueList(
    environmentId === null || from === null
      ? []
      : [
          {
            environmentId,
            input: { state: "open", from, host: PLANE_HOST, limit: OPEN_LIMIT, ...involvement },
          },
          {
            environmentId,
            input: { state: "closed", from, host: PLANE_HOST, limit: CLOSED_LIMIT, ...involvement },
          },
        ],
  );
  const candidates = useEnvironmentQuery(
    environmentId === null || from === null
      ? null
      : issueEnvironment.candidates({ environmentId, input: from }),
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
  const stateOf = useIssueStateOf(environmentId);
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

  const move = useMoveIssue(environmentId);
  const moveTask = async (entry: IssueListEntry, state: IssueState) => {
    if (from === null || stateOf(entry).name === state.name) return;
    const result = await move({ ...from, key: entry.key }, entry, state);
    if (result?._tag !== "Failure") return;
    toastManager.add({
      type: "error",
      title: m(msg("The task could not be moved")),
      description: readableFailure(
        squashAtomCommandFailure(result),
        m(msg("The tracker refused it.")),
      ),
    });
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
            environments={capable}
            environmentId={environmentId}
            account={account}
            scope={scope.key}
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
    if (from === null) return null;
    return (
      <TaskBoard
        environmentId={environmentId}
        from={from}
        columns={columns}
        tasks={tasks}
        capped={capped}
        stateOf={stateOf}
        selectedKey={selected?.key ?? search.task ?? null}
        runProjects={linked.length > 0 ? linked : projects}
        onOpen={(task) => updateSearch({ task: task.key })}
        onMove={(task, state) => void moveTask(task, state)}
      />
    );
  })();

  const panelOpen = search.task !== undefined && from !== null && scope !== null;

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
            className="gap-3 border-b border-hairline"
          >
            <h1 className="shrink-0 text-15 font-semibold">
              <T context="page title, a board of Plane work items">Tasks</T>
            </h1>
            <div className="flex min-w-0 flex-1 items-center gap-2 overflow-x-auto [scrollbar-width:none] [-webkit-app-region:no-drag]">
              {environmentId !== null && capable.length > 1 ? (
                <Picker
                  label={gt`Machine`}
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
              {account !== null && scope !== null ? (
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
              {environmentId !== null && account !== null && scope !== null && reader !== null ? (
                <LinkedProjectsMenu
                  environments={capable}
                  environmentId={environmentId}
                  account={account}
                  scope={scope.key}
                />
              ) : null}
              {listError !== null ? (
                <span className="min-w-0 truncate text-xs text-destructive">{listError}</span>
              ) : null}
            </div>
            {from !== null ? (
              <div className="flex shrink-0 items-center gap-1 [-webkit-app-region:no-drag]">
                <Button
                  size="compact"
                  variant="outline"
                  aria-pressed={mine}
                  data-pressed={mine ? "" : undefined}
                  onClick={() => updateSearch({ mine: mine ? undefined : "1", task: undefined })}
                >
                  <ListFilterIcon aria-hidden className="size-3.5" />
                  <T context="filter, tasks assigned to me">Mine</T>
                </Button>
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

          {body}
        </div>

        {panelOpen && environmentId !== null ? (
          <aside
            className="flex w-full shrink-0 animate-fade-in flex-col border-l border-hairline bg-background max-md:fixed max-md:inset-0 max-md:z-40 md:w-[min(44rem,50%)]"
            aria-label={gt`Task`}
          >
            <div className="flex h-10 shrink-0 items-center gap-2 border-b border-hairline px-3 [-webkit-app-region:no-drag]">
              <PlaneIcon aria-hidden className="size-3.5 text-muted-foreground" />
              <span className="min-w-0 flex-1 truncate text-13 font-medium">{scope.name}</span>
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
                  reference={{ ...from, key: search.task }}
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
    <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center text-13 text-muted-foreground">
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
        render={<Button size="compact" variant="outline" className="max-w-56 shrink-0" />}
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

/** The signed-in Plane accounts a server holds. */
function planeAccounts(list: IssueTrackerConnectionList | null | undefined) {
  return [...(list?.trackers ?? []), ...(list?.accounts ?? [])].filter(
    (connection) => connection.tracker === PLANE && connection.account !== null,
  );
}

/**
 * Which T3 projects read this Plane project, on every connected server. One Plane project can
 * feed several T3 projects, and a T3 project can read several Plane projects of the same account.
 * A project on several machines is one row: toggling it links or unlinks it on each of them.
 */
function LinkedProjectsMenu({
  environments,
  environmentId,
  account,
  scope,
}: {
  environments: ReadonlyArray<{ readonly environmentId: EnvironmentId; readonly label: string }>;
  environmentId: EnvironmentId;
  account: IssueTrackerConnection;
  scope: string;
}) {
  const gt = useGT();
  const m = useMessages();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [pending, setPending] = useState(false);
  // A bind replaces the project's whole binding, and the refreshed list lands a round trip later:
  // until it does, what was written stands in for the stale scopes it was written over.
  const [written, setWritten] = useState<
    Partial<Record<string, { readonly over: string; readonly scopes: ReadonlyArray<string> }>>
  >({});
  const bind = useAtomCommand(issueTrackerEnvironment.bindProject, { reportFailure: false });
  const lists = useAtomValue(
    issueTrackerConnectionListsAtom(
      environmentIdsKey(environments.map((environment) => environment.environmentId)),
    ),
  );
  const groups = pickableProjectGroups(
    useSortedProjectGroups(
      new Map(environments.map((environment) => [environment.environmentId, environment.label])),
    ),
  );

  // Another server reads the Plane project with its own account of the same workspace.
  const machines = new Map(
    environments.map((environment, index) => {
      const list = lists[index] ?? null;
      const machineAccount =
        environment.environmentId === environmentId
          ? account
          : (planeAccounts(list).find(
              (candidate) =>
                (candidate.workspace ?? "").toLowerCase() ===
                  (account.workspace ?? "").toLowerCase() &&
                candidate.scopes.some((known) => known.key === scope),
            ) ?? null);
      return [
        environment.environmentId,
        { account: machineAccount, bindings: issueTrackerBindings(list) },
      ] as const;
    }),
  );

  const rows = new Map<string, LinkRow>();
  for (const group of groups) {
    for (const project of group.memberProjects) {
      const machine = machines.get(project.environmentId);
      if (machine === undefined || project.isScratch === true) continue;
      const binding = machine.bindings[project.id];
      const writeKey = `${project.environmentId}\n${project.id}`;
      const listed =
        machine.account === null ? [] : boundIssueTrackerScopes(machine.account, binding);
      const write = written[writeKey];
      const member: LinkMember = {
        environmentId: project.environmentId,
        projectId: project.id,
        account: machine.account,
        writeKey,
        listed,
        scopes:
          write !== undefined && write.over === JSON.stringify(listed) ? write.scopes : listed,
        // A project reads one tracker account; another one's binding is changed in Settings.
        usable:
          machine.account !== null &&
          (binding === undefined ||
            (binding.tracker === machine.account.tracker &&
              binding.accountId === machine.account.accountId)),
      };
      const key = group.displayName.toLowerCase();
      const row = rows.get(key);
      if (row === undefined) {
        rows.set(key, { key, title: group.displayName, group, members: [member] });
      } else {
        row.members.push(member);
      }
    }
  }
  const items = [...rows.values()].toSorted((a, b) => a.title.localeCompare(b.title));
  const usableOf = (row: LinkRow) => row.members.filter((member) => member.usable);
  const isLinked = (row: LinkRow) => {
    const usable = usableOf(row);
    return usable.length > 0 && usable.every((member) => member.scopes.includes(scope));
  };
  const linkedCount = items.filter(isLinked).length;
  const needle = query.trim().normalize("NFD").toLowerCase();
  const filteredItems = items.filter((row) =>
    row.title.normalize("NFD").toLowerCase().includes(needle),
  );

  const toggle = async (row: LinkRow) => {
    if (pending) return;
    const link = !isLinked(row);
    setPending(true);
    for (const member of usableOf(row)) {
      if (member.account === null || member.scopes.includes(scope) === link) continue;
      const next = link ? [...member.scopes, scope] : member.scopes.filter((key) => key !== scope);
      const result = await bind({
        environmentId: member.environmentId,
        input: issueTrackerBindInput(
          member.projectId,
          member.account,
          issueTrackerBindingFor(member.account, member.scopes, next),
        ),
      });
      if (result._tag === "Failure") {
        toastManager.add({
          type: "error",
          title: m(msg("The project could not be linked")),
          description: readableFailure(
            squashAtomCommandFailure(result),
            m(msg("The server refused it.")),
          ),
        });
        continue;
      }
      const over = JSON.stringify(member.listed);
      setWritten((all) => ({ ...all, [member.writeKey]: { over, scopes: next } }));
      refreshIssueLists(member.environmentId);
    }
    setPending(false);
  };

  return (
    <Combobox
      multiple
      items={items}
      filteredItems={filteredItems}
      filter={null}
      autoHighlight
      open={open}
      itemToStringLabel={(row) => row.title}
      isItemEqualToValue={(a, b) => a.key === b.key}
      value={items.filter(isLinked)}
      onOpenChange={(nextOpen) => {
        setOpen(nextOpen);
        if (!nextOpen) setQuery("");
      }}
      onValueChange={(next) => {
        const keys = new Set(next.map((row) => row.key));
        const changed = items.find((row) => keys.has(row.key) !== isLinked(row));
        if (changed !== undefined) void toggle(changed);
      }}
    >
      <ComboboxTrigger
        aria-label={gt`Linked projects`}
        render={<Button size="compact" variant="outline" className="shrink-0" />}
      >
        <Link2Icon aria-hidden className="size-3.5" />
        {linkedCount === 0 ? gt`Link a project` : gt`${{ count: linkedCount }} linked`}
        <ChevronDownIcon aria-hidden className="size-3.5 opacity-60" />
      </ComboboxTrigger>
      <ComboboxPopup align="start" className="w-72">
        <ComboboxSearchInput
          aria-label={gt`Search projects`}
          placeholder={gt`Search projects`}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <ComboboxEmpty>
          <T>No matches found.</T>
        </ComboboxEmpty>
        <ComboboxList scrollAreaClassName="max-h-80">
          {(row: LinkRow) => {
            const usable = usableOf(row).length > 0;
            return (
              <ComboboxItem key={row.key} value={row} disabled={!usable} selectedFill={false}>
                <ProjectFavicon
                  project={row.group}
                  fallbackProjects={groupIconFallbacks(row.group.memberProjects, row.group)}
                  className="size-4 shrink-0"
                />
                <span className="min-w-0 flex-1 truncate">{row.title}</span>
                {row.members.every((member) => member.account === null) ? (
                  <span className="shrink-0 text-muted-foreground text-xs">
                    {gt`not connected to Plane`}
                  </span>
                ) : isLinked(row) ? (
                  <CheckIcon aria-hidden className="size-3.5 shrink-0" />
                ) : null}
              </ComboboxItem>
            );
          }}
        </ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}

type LinkMember = {
  readonly environmentId: EnvironmentId;
  readonly projectId: ProjectId;
  readonly account: IssueTrackerConnection | null;
  readonly writeKey: string;
  readonly listed: ReadonlyArray<string>;
  readonly scopes: ReadonlyArray<string>;
  readonly usable: boolean;
};
type LinkRow = {
  readonly key: string;
  readonly title: string;
  readonly group: SidebarProjectSnapshot;
  readonly members: LinkMember[];
};

type TaskProject = { readonly id: ProjectId; readonly title: string };
type LinkedThread = { readonly threadId: ThreadId; readonly title: string };
type TaskScopeRef = {
  readonly projectId: ProjectId;
  readonly tracker: IssueTrackerKind;
  readonly host: string;
  readonly scope: string;
};

/** What the new thread's composer opens with; the agent reads the rest with `read_issue`. */
function taskPrompt(task: IssueListEntry) {
  // oxlint-disable-next-line t3code/no-untranslated-copy -- prompt sent to the agent
  return `Work on ${task.displayKey}: ${task.title}\n${task.url}\n\nRead the full issue with read_issue first, including its images and attachments.`;
}

function TaskBoard({
  environmentId,
  from,
  columns,
  tasks,
  capped,
  stateOf,
  selectedKey,
  runProjects,
  onOpen,
  onMove,
}: {
  environmentId: EnvironmentId;
  from: TaskScopeRef;
  columns: ReadonlyArray<IssueState>;
  tasks: ReadonlyArray<IssueListEntry>;
  capped: ReadonlySet<IssueState["category"]>;
  stateOf: (task: IssueListEntry) => IssueState;
  selectedKey: string | null;
  /** Where "Run with agent" may start a thread: the linked projects, else every project. */
  runProjects: ReadonlyArray<TaskProject>;
  onOpen: (task: IssueListEntry) => void;
  onMove: (task: IssueListEntry, state: IssueState) => void;
}) {
  const navigate = useNavigate();
  const newThread = useNewThreadHandler();
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  // Thread shells are already in the client store and carry their issue links, so the chip
  // costs no request. The quiet list holds still through streaming ticks.
  const shells = useQuietThreadShells();
  const linkedThreads = new Map<string, LinkedThread>();
  for (const shell of shells) {
    if (shell.environmentId !== environmentId || shell.archivedAt !== null) continue;
    for (const issue of shell.issues ?? []) {
      if (issue.tracker !== from.tracker || issue.scope !== from.scope) continue;
      if (!linkedThreads.has(issue.key)) {
        linkedThreads.set(issue.key, { threadId: shell.id, title: shell.title });
      }
    }
  }

  const openThread = (threadId: ThreadId) =>
    void navigate({
      to: "/$environmentId/$threadId",
      params: buildThreadRouteParams({ environmentId, threadId }),
    });
  const runWithAgent = async (task: IssueListEntry, projectId: ProjectId) => {
    const opened = await newThread(scopeProjectRef(environmentId, projectId), {
      prompt: taskPrompt(task),
    }).catch(() => null);
    if (opened === null) return;
    linkIssueOnFirstSend(opened.draftId, {
      tracker: from.tracker,
      host: from.host,
      scope: from.scope,
      key: task.key,
      projectId: from.projectId,
      url: task.url,
      displayKey: task.displayKey,
      title: task.title,
    });
  };

  return (
    <div className="flex min-h-0 flex-1 snap-x scroll-px-4 gap-3 overflow-x-auto px-4 pt-3 pb-4 max-sm:snap-mandatory">
      {columns.map((state) => (
        <BoardColumn
          key={state.name}
          state={state}
          states={columns}
          tasks={tasks.filter((task) => stateOf(task).name === state.name)}
          capped={capped.has(state.category)}
          selectedKey={selectedKey}
          linkedThreads={linkedThreads}
          runProjects={canOperate ? runProjects : NO_PROJECTS}
          onOpen={onOpen}
          onOpenThread={openThread}
          onRun={(task, projectId) => void runWithAgent(task, projectId)}
          onMove={onMove}
          onDrop={(key) => {
            const task = tasks.find((candidate) => candidate.key === key);
            if (task !== undefined) onMove(task, state);
          }}
        />
      ))}
    </div>
  );
}

const NO_PROJECTS: ReadonlyArray<TaskProject> = [];

function BoardColumn({
  state,
  states,
  tasks,
  capped,
  selectedKey,
  linkedThreads,
  runProjects,
  onOpen,
  onOpenThread,
  onRun,
  onMove,
  onDrop,
}: {
  state: IssueState;
  states: ReadonlyArray<IssueState>;
  tasks: ReadonlyArray<IssueListEntry>;
  /** Only the newest tasks of this column were read. */
  capped: boolean;
  selectedKey: string | null;
  linkedThreads: ReadonlyMap<string, LinkedThread>;
  runProjects: ReadonlyArray<TaskProject>;
  onOpen: (task: IssueListEntry) => void;
  onOpenThread: (threadId: ThreadId) => void;
  onRun: (task: IssueListEntry, projectId: ProjectId) => void;
  onMove: (task: IssueListEntry, state: IssueState) => void;
  onDrop: (key: string) => void;
}) {
  const [dropping, setDropping] = useState(false);
  const presentation = issueStatePresentation(state);
  return (
    <section
      className={cn(
        "flex min-h-0 w-72 shrink-0 animate-rise-in snap-start flex-col rounded-xl transition-colors duration-150 max-sm:w-[85vw]",
        dropping && "bg-accent/60",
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
      <h2 className="flex h-8 shrink-0 items-center gap-2 px-2 text-13 font-semibold">
        {state.color === undefined ? (
          <presentation.Icon
            aria-hidden
            className={cn("size-3.5 shrink-0", presentation.toneClassName)}
          />
        ) : (
          <span
            aria-hidden
            className="size-2 shrink-0 rounded-full"
            style={{ backgroundColor: state.color }}
          />
        )}
        <span className="min-w-0 truncate">{state.name}</span>
        <span className="font-normal text-muted-foreground tabular-nums">
          {tasks.length}
          {capped && tasks.length > 0 ? "+" : null}
        </span>
      </h2>
      <ol className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto px-1 pt-1 pb-2">
        {tasks.map((task) => (
          <li key={task.key}>
            <TaskCard
              task={task}
              compact={state.category === "closed"}
              selected={task.key === selectedKey}
              states={states}
              currentState={state.name}
              linkedThread={linkedThreads.get(task.key) ?? null}
              runProjects={runProjects}
              onOpen={onOpen}
              onOpenThread={onOpenThread}
              onRun={onRun}
              onMove={onMove}
            />
          </li>
        ))}
      </ol>
    </section>
  );
}

const PRIORITY_TONE: Record<IssuePriority, string> = {
  urgent: "text-destructive",
  high: "text-warning",
  medium: "text-primary",
  low: "text-muted-foreground",
};

function TaskPriority({ priority }: { priority: IssuePriority }) {
  const gt = useGT();
  const label = {
    urgent: gt({ context: "issue priority" })`Urgent`,
    high: gt({ context: "issue priority" })`High`,
    medium: gt({ context: "issue priority" })`Medium`,
    low: gt({ context: "issue priority" })`Low`,
  }[priority];
  return (
    <span
      className={cn("inline-flex shrink-0 items-center gap-1 text-2xs", PRIORITY_TONE[priority])}
    >
      <FlagIcon aria-hidden className="size-3.5 shrink-0" />
      {label}
    </span>
  );
}

function TaskCard({
  task,
  compact,
  selected,
  states,
  currentState,
  linkedThread,
  runProjects,
  onOpen,
  onOpenThread,
  onRun,
  onMove,
}: {
  task: IssueListEntry;
  /** One line: the finished columns only need the key and the title. */
  compact: boolean;
  selected: boolean;
  states: ReadonlyArray<IssueState>;
  currentState: string;
  linkedThread: LinkedThread | null;
  runProjects: ReadonlyArray<TaskProject>;
  onOpen: (task: IssueListEntry) => void;
  onOpenThread: (threadId: ThreadId) => void;
  onRun: (task: IssueListEntry, projectId: ProjectId) => void;
  onMove: (task: IssueListEntry, state: IssueState) => void;
}) {
  const gt = useGT();
  const days = issueDayRange(task.startDate, task.dueDate);
  const moveTargets = states.filter((state) => state.name !== currentState);
  const openInPlane = () => void readLocalApi()?.shell.openExternal(task.url);

  const showContextMenu = async (event: MouseEvent) => {
    const api = readLocalApi();
    if (api === undefined) return;
    event.preventDefault();
    const items: ContextMenuItem<string>[] = [{ id: "open", label: gt`Open task` }];
    if (runProjects.length === 1) {
      items.push({ id: `run:${runProjects[0]!.id}`, label: gt`Run with agent` });
    } else if (runProjects.length > 1) {
      items.push({
        id: "run",
        label: gt`Run with agent`,
        children: runProjects.map((project) => ({ id: `run:${project.id}`, label: project.title })),
      });
    }
    if (linkedThread !== null) items.push({ id: "thread", label: gt`Open linked thread` });
    if (moveTargets.length > 0) {
      items.push({
        id: "move",
        label: gt`Move to`,
        children: moveTargets.map((state) => ({ id: `move:${state.name}`, label: state.name })),
      });
    }
    items.push({ id: "plane", label: gt`Open in Plane`, separatorBefore: true });
    const action = await api.contextMenu.show(
      items,
      { x: event.clientX, y: event.clientY },
      contextMenuSourceOf(event),
    );
    if (action === null) return;
    if (action === "open") onOpen(task);
    else if (action === "thread" && linkedThread !== null) onOpenThread(linkedThread.threadId);
    else if (action === "plane") openInPlane();
    else if (action.startsWith("run:")) {
      const project = runProjects.find((candidate) => `run:${candidate.id}` === action);
      if (project !== undefined) onRun(task, project.id);
    } else if (action.startsWith("move:")) {
      const state = moveTargets.find((candidate) => `move:${candidate.name}` === action);
      if (state !== undefined) onMove(task, state);
    }
  };

  const menu = (
    <Menu>
      <MenuTrigger
        aria-label={gt`Actions for ${{ task: task.displayKey }}`}
        render={<Button size="icon-micro" variant="ghost-muted" />}
      >
        <EllipsisIcon aria-hidden />
      </MenuTrigger>
      <MenuPopup align="end">
        {runProjects.length === 1 ? (
          <MenuItem onClick={() => onRun(task, runProjects[0]!.id)}>
            <MagicWandIcon aria-hidden />
            {gt`Run with agent`}
          </MenuItem>
        ) : runProjects.length > 1 ? (
          <MenuSub>
            <MenuSubTrigger>
              <MagicWandIcon aria-hidden />
              {gt`Run with agent`}
            </MenuSubTrigger>
            <MenuSubPopup className="max-h-80">
              {runProjects.map((project) => (
                <MenuItem key={project.id} onClick={() => onRun(task, project.id)}>
                  <span className="min-w-0 truncate">{project.title}</span>
                </MenuItem>
              ))}
            </MenuSubPopup>
          </MenuSub>
        ) : null}
        {linkedThread === null ? null : (
          <MenuItem onClick={() => onOpenThread(linkedThread.threadId)}>
            <MessageSquareIcon aria-hidden />
            {gt`Open linked thread`}
          </MenuItem>
        )}
        {moveTargets.length > 0 ? (
          <MenuSub>
            <MenuSubTrigger>{gt`Move to`}</MenuSubTrigger>
            <MenuSubPopup className="max-h-80">
              {moveTargets.map((state) => (
                <MenuItem key={state.name} onClick={() => onMove(task, state)}>
                  <span className="min-w-0 truncate">{state.name}</span>
                </MenuItem>
              ))}
            </MenuSubPopup>
          </MenuSub>
        ) : null}
        <MenuSeparator />
        <MenuItem onClick={openInPlane}>
          <ExternalLinkIcon aria-hidden />
          {gt`Open in Plane`}
        </MenuItem>
      </MenuPopup>
    </Menu>
  );

  const threadChip =
    linkedThread === null ? null : (
      <button
        type="button"
        aria-label={gt`Open linked thread: ${{ title: linkedThread.title }}`}
        onClick={() => onOpenThread(linkedThread.threadId)}
        className="pointer-events-auto inline-flex h-5 max-w-36 min-w-0 items-center gap-1 rounded-md border border-hairline px-1.5 text-2xs text-muted-foreground outline-none transition-colors duration-150 hover:bg-background hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
      >
        <MessageSquareIcon aria-hidden className="size-3 shrink-0" />
        <span className="min-w-0 truncate">{linkedThread.title}</span>
      </button>
    );

  // The whole card opens the task through a button stretched under its content, so the menu
  // and the thread chip stay real buttons instead of nesting inside one.
  return (
    <article
      draggable
      data-selected={selected}
      onDragStart={(event) => {
        event.dataTransfer.setData(DRAG_TYPE, task.key);
        event.dataTransfer.effectAllowed = "move";
      }}
      onContextMenu={(event) => void showContextMenu(event)}
      className="panel-surface relative rounded-xl transition-colors duration-150 hover:bg-accent data-[selected=true]:border-input data-[selected=true]:bg-accent"
    >
      <button
        type="button"
        aria-label={`${task.displayKey} ${task.title}`}
        aria-pressed={selected}
        onClick={() => onOpen(task)}
        className="absolute inset-0 rounded-xl outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
      />
      {compact ? (
        <div className="pointer-events-none relative flex h-9 items-center gap-2 pr-2 pl-3">
          <CircleCheckIcon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
          <span className="shrink-0 font-mono text-2xs text-muted-foreground">
            {task.displayKey}
          </span>
          <span className="min-w-0 flex-1 truncate text-13 text-muted-foreground">
            {task.title}
          </span>
          {threadChip}
          <span className="pointer-events-auto flex shrink-0">{menu}</span>
        </div>
      ) : (
        <div className="pointer-events-none relative flex flex-col gap-2 p-3">
          <div className="flex h-5 items-center gap-2">
            <span className="min-w-0 flex-1 truncate font-mono text-2xs text-muted-foreground">
              {task.displayKey}
            </span>
            {task.priority === undefined ? null : <TaskPriority priority={task.priority} />}
            <span className="pointer-events-auto -mr-1 flex shrink-0">{menu}</span>
          </div>
          <span className="line-clamp-3 text-13 leading-snug font-medium">{task.title}</span>
          {task.labels.length > 0 || days !== null ? (
            <div className="flex items-center gap-1">
              <span className="flex min-w-0 flex-1 flex-wrap items-center gap-1">
                {task.labels.map((label) => (
                  <PullRequestLabelChip key={label.name} label={label} className="max-w-32" />
                ))}
              </span>
              {days === null ? null : (
                <span className="inline-flex shrink-0 items-center gap-1 self-start text-2xs text-muted-foreground">
                  <CalendarIcon aria-hidden className="size-3.5" />
                  {days}
                </span>
              )}
            </div>
          ) : null}
          {task.assignees.length > 0 || threadChip !== null ? (
            <div className="flex h-5 items-center gap-2">
              <span className="flex min-w-0 flex-1 items-center -space-x-1">
                {task.assignees.slice(0, 4).map((actor) => (
                  <PullRequestActorAvatar
                    key={actor.login}
                    actor={actor}
                    className="size-5 ring-2 ring-card"
                  />
                ))}
              </span>
              {threadChip}
            </div>
          ) : null}
        </div>
      )}
    </article>
  );
}
