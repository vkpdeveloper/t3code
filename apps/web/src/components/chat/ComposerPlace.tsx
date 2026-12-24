import type { ScopedProjectRef } from "@t3tools/contracts/environment";
import { scopedProjectKey, scopeProjectRef } from "@t3tools/client-runtime/environment";
import { isScratchProject } from "@t3tools/client-runtime/state/projects";
import {
  groupIconFallbacks,
  pickableProjectGroups,
} from "@t3tools/client-runtime/state/project-grouping";
import { T, useGT, Var } from "gt-react";
import {
  type ComponentProps,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";

import { openCommandPalette } from "~/commandPaletteBus";
import { useComposerDraftStore, type DraftId } from "~/composerDraftStore";
import { useNewThreadHandler } from "~/hooks/useHandleNewThread";
import { useScratchProject } from "~/hooks/useScratchProject";
import { CheckIcon, ChevronDownIcon, FolderPlusIcon } from "~/lib/icons";
import { moveDraftToProject } from "~/lib/moveDraftToProject";
import { cn } from "~/lib/utils";
import { buildSidebarProjectPickerEntries } from "~/sidebarProjectGrouping";
import { useEnvironments } from "~/state/environments";
import { useSortedProjectGroups } from "../CommandPaletteLookups";
import { ProjectFavicon, type ProjectFaviconProject } from "../ProjectFavicon";
import { ShortcutKeys } from "../ui/kbd";
import { Popover, PopoverPopup, PopoverTrigger } from "../ui/popover";
import { ComposerControl } from "./ComposerControl";
import { useComposerMenuProps } from "./composerEventScope";

export type PlaceColumnId = "project" | "branch" | "machine";

interface PlacePickerState {
  readonly column: PlaceColumnId | null;
  /** Null until a key moves it: the column's chosen row is the active one. */
  readonly index: number | null;
  readonly query: string;
}

const CLOSED: PlacePickerState = { column: null, index: null, query: "" };

/** The open column, the highlighted row and what was typed into it. Closed while `column` is null. */
export function usePlacePicker() {
  const [state, setState] = useState(CLOSED);
  return {
    state,
    setState,
    openAt: (column: PlaceColumnId) => setState({ column, index: null, query: "" }),
    close: () => setState(CLOSED),
  };
}

type PlacePicker = ReturnType<typeof usePlacePicker>;

export interface PlaceRowData {
  readonly key: string;
  readonly label: string;
  readonly icon?: ReactNode;
  readonly note?: string | null | undefined;
  readonly selected?: boolean;
  readonly disabled?: boolean;
  readonly onPick: () => void;
}

export function filterPlaceRows<Row extends { readonly label: string }>(
  rows: ReadonlyArray<Row>,
  query: string,
): ReadonlyArray<Row> {
  const needle = query.trim().toLowerCase();
  return needle.length === 0
    ? rows
    : rows.filter((row) => row.label.toLowerCase().includes(needle));
}

/** Whether row `index` is the highlighted one. With no index yet, the chosen row is. */
export function isPlaceRowActive(
  active: number | null | undefined,
  index: number,
  selected: boolean,
): boolean {
  return active === undefined ? false : active === null ? selected : active === index;
}

export function PlaceRow({
  active = false,
  selected = false,
  icon,
  note,
  className,
  children,
  ...props
}: ComponentProps<"button"> & {
  readonly active?: boolean;
  readonly selected?: boolean;
  readonly icon?: ReactNode;
  readonly note?: ReactNode;
}) {
  return (
    <button
      type="button"
      role="option"
      tabIndex={-1}
      aria-selected={selected}
      data-place-row=""
      data-active={active ? "" : undefined}
      className={cn(
        "flex h-8 w-full min-w-0 shrink-0 cursor-pointer items-center gap-2 rounded-md px-2 text-left text-foreground/85 text-13 outline-none transition-colors duration-120 hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-45 data-active:bg-accent data-active:text-foreground [&_svg]:shrink-0",
        className,
      )}
      {...props}
    >
      {icon}
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {note ? <span className="shrink-0 text-2xs text-muted-foreground/70">{note}</span> : null}
      {selected ? <CheckIcon className="size-3.5 text-muted-foreground" /> : null}
    </button>
  );
}

export function PlaceRows({
  rows,
  query,
  active,
}: {
  readonly rows: ReadonlyArray<PlaceRowData>;
  readonly query: string;
  /** Undefined when another column holds the highlight. */
  readonly active: number | null | undefined;
}) {
  return filterPlaceRows(rows, query).map((row, index) => (
    <PlaceRow
      key={row.key}
      icon={row.icon}
      note={row.note}
      selected={row.selected === true}
      active={isPlaceRowActive(active, index, row.selected === true)}
      disabled={row.disabled}
      onClick={row.onPick}
    >
      {row.label}
    </PlaceRow>
  ));
}

export function PlaceNote({ className, ...props }: ComponentProps<"div">) {
  return (
    <div className={cn("px-2 py-1.5 text-muted-foreground/70 text-xs", className)} {...props} />
  );
}

export interface PlaceColumn {
  readonly id: PlaceColumnId;
  readonly label: string;
  readonly shortcutLabel: string | null;
  readonly content: ReactNode;
}

function columnRows(root: HTMLElement | null, column: PlaceColumnId) {
  return Array.from(
    root?.querySelectorAll<HTMLButtonElement>(`[data-place-column="${column}"] [data-place-row]`) ??
      [],
  );
}

/**
 * One popover for where a new thread runs. Focus stays on the popover: arrows move the
 * highlight within and across columns, typing filters the highlighted column, Enter picks.
 */
export function ComposerPlacePicker({
  picker,
  columns,
  label,
  children,
}: {
  readonly picker: PlacePicker;
  readonly columns: ReadonlyArray<PlaceColumn>;
  /** Names the trigger for assistive tech; `children` is what it shows. */
  readonly label: string;
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const { state, setState } = picker;
  const rootRef = useRef<HTMLDivElement>(null);
  const menuProps = useComposerMenuProps();
  const open = state.column !== null && columns.length > 0;
  const activeColumn = columns.find((column) => column.id === state.column) ?? columns[0];

  const highlight = (column: PlaceColumnId, index: number | null, query: string) => {
    flushSync(() => setState({ column, index, query }));
    rootRef.current
      ?.querySelector(`[data-place-column="${column}"] [data-active]`)
      ?.scrollIntoView({ block: "nearest" });
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!activeColumn || event.nativeEvent.isComposing) return;
    const rows = columnRows(rootRef.current, activeColumn.id);
    const current = rows.findIndex((row) => row.hasAttribute("data-active"));
    const handled = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      handled();
      if (rows.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      const next = current < 0 ? 0 : Math.min(rows.length - 1, Math.max(0, current + step));
      highlight(activeColumn.id, next, state.query);
      return;
    }
    const sideways =
      event.key === "ArrowRight" || (event.key === "Tab" && !event.shiftKey)
        ? 1
        : event.key === "ArrowLeft" || (event.key === "Tab" && event.shiftKey)
          ? -1
          : 0;
    if (sideways !== 0) {
      handled();
      const position = columns.findIndex((column) => column.id === activeColumn.id);
      const next = columns[position + sideways];
      if (next) highlight(next.id, null, "");
      return;
    }
    if (event.key === "Enter") {
      handled();
      (rows[current] ?? rows[0])?.click();
      return;
    }
    if (event.key === "Escape" && state.query.length > 0) {
      handled();
      highlight(activeColumn.id, null, "");
      return;
    }
    if (event.key === "Backspace") {
      handled();
      const query = state.query.slice(0, -1);
      highlight(activeColumn.id, query.length > 0 ? 0 : null, query);
      return;
    }
    if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (event.key === " " && state.query.length === 0) return;
      handled();
      highlight(activeColumn.id, 0, state.query + event.key);
    }
  };

  return (
    <Popover
      open={open}
      onOpenChange={(nextOpen) => {
        if (nextOpen) picker.openAt(columns[0]?.id ?? "branch");
        else picker.close();
      }}
    >
      <PopoverTrigger
        render={<ComposerControl size="xs" />}
        className="min-w-0 max-w-full shrink justify-start gap-1.5 data-popup-open:bg-accent data-popup-open:text-foreground"
        aria-label={label}
        data-composer-context-control
        data-composer-place="picker"
      >
        {children}
        <ChevronDownIcon data-composer-control-chevron className="size-3 opacity-60" />
      </PopoverTrigger>
      <PopoverPopup
        side="top"
        align="start"
        sideOffset={8}
        padding="none"
        initialFocus={rootRef}
        aria-label={gt`Where the thread runs`}
        {...menuProps}
      >
        <div
          ref={rootRef}
          tabIndex={-1}
          data-composer-place-picker=""
          className="flex max-w-[calc(100vw-2rem)] animate-pop-in divide-x divide-hairline outline-none max-sm:flex-col max-sm:divide-x-0 max-sm:divide-y"
          onKeyDown={onKeyDown}
        >
          {columns.map((column) => {
            const focused = column.id === activeColumn?.id;
            return (
              <div
                key={column.id}
                role="listbox"
                aria-label={column.label}
                data-place-column={column.id}
                data-focused={focused ? "" : undefined}
                className="flex max-h-72 w-60 min-w-0 flex-col p-1.5 max-sm:max-h-44 max-sm:w-auto"
                onPointerDown={() => {
                  if (!focused) setState({ column: column.id, index: null, query: "" });
                }}
              >
                <div className="flex h-7 shrink-0 items-center justify-between gap-2 px-2">
                  {focused && state.query.length > 0 ? (
                    <span className="min-w-0 truncate text-foreground text-xs">{state.query}</span>
                  ) : (
                    <span className={cn("section-label", focused && "text-foreground/80")}>
                      {column.label}
                    </span>
                  )}
                  {column.shortcutLabel ? <ShortcutKeys label={column.shortcutLabel} /> : null}
                </div>
                <div className="flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain">
                  {column.content}
                </div>
              </div>
            );
          })}
        </div>
      </PopoverPopup>
    </Popover>
  );
}

/** "project / branch on Machine": what a thread's place reads as, on the button and as plain text. */
export function ComposerPlaceSummary({
  project,
  branch,
  machine,
}: {
  readonly project: ProjectFaviconProject;
  readonly branch: ReactNode;
  readonly machine: ReactNode;
}) {
  const where = (
    <span className="flex min-w-0 items-center gap-1.5">
      <ProjectFavicon project={project} className="size-3.5 shrink-0" />
      <span className="min-w-0 truncate">{project.title}</span>
      {branch ? (
        <>
          <span aria-hidden className="text-muted-foreground/45">
            /
          </span>
          {branch}
        </>
      ) : null}
    </span>
  );
  return machine ? (
    <span className="flex min-w-0 items-center gap-1.5 [&>span:last-child]:shrink-0">
      <T context="where a thread runs: its project and branch, then the machine">
        <Var>{where}</Var> on <Var>{machine}</Var>
      </T>
    </span>
  ) : (
    where
  );
}

/** A started thread's place. Plain text: its project, branch and machine no longer change. */
export function ComposerPlaceText({ className, ...props }: ComponentProps<"div">) {
  return (
    <div
      data-composer-context-control
      data-composer-place="text"
      className={cn(
        "flex h-7 min-w-0 items-center gap-1.5 px-1.5 text-muted-foreground text-xs",
        className,
      )}
      {...props}
    />
  );
}

/** Projects a draft can move to. Mounted only while the picker is open. */
export function ComposerPlaceProjectColumn({
  draftId,
  activeProjectRef,
  query,
  active,
  onPicked,
}: {
  readonly draftId: DraftId;
  readonly activeProjectRef: ScopedProjectRef;
  readonly query: string;
  readonly active: number | null | undefined;
  readonly onPicked: () => void;
}) {
  const gt = useGT();
  const { environments } = useEnvironments();
  const { scratchWorkspaceRootFor } = useScratchProject();
  const openProjectDraft = useNewThreadHandler();
  const projectGroups = useSortedProjectGroups(
    new Map(environments.map((environment) => [environment.environmentId, environment.label])),
  );
  const entries = buildSidebarProjectPickerEntries({
    groups: pickableProjectGroups(projectGroups),
    preferredProjectRef: activeProjectRef,
  }).filter(
    ({ targetProject }) =>
      !isScratchProject(targetProject, scratchWorkspaceRootFor(targetProject.environmentId)),
  );
  const activeKey = scopedProjectKey(activeProjectRef);
  const rows = filterPlaceRows(
    entries.map((entry) => ({
      entry,
      label: entry.group.displayName,
      selected: entry.group.memberProjectRefs.some(
        (projectRef) => scopedProjectKey(projectRef) === activeKey,
      ),
    })),
    query,
  );
  return (
    <>
      {rows.map(({ entry, label, selected }, index) => (
        <PlaceRow
          key={entry.group.projectKey}
          icon={
            <ProjectFavicon
              project={entry.group}
              fallbackProjects={groupIconFallbacks(entry.group.memberProjects, entry.group)}
              className="size-4"
            />
          }
          selected={selected}
          active={isPlaceRowActive(active, index, selected)}
          onClick={() => {
            onPicked();
            if (selected) return;
            const project = entry.targetProject;
            if (moveDraftToProject(draftId, project)) return;
            const projectRef = scopeProjectRef(project.environmentId, project.id);
            const group = useComposerDraftStore.getState().getDraftSession(draftId)?.group;
            void (group ? openProjectDraft(projectRef, { group }) : openProjectDraft(projectRef));
          }}
        >
          {label}
        </PlaceRow>
      ))}
      {query.trim().length === 0 ? (
        <PlaceRow
          icon={<FolderPlusIcon className="size-4 text-muted-foreground" />}
          active={isPlaceRowActive(active, rows.length, false)}
          onClick={() => {
            onPicked();
            openCommandPalette({ open: "add-project", draftId });
          }}
        >
          {gt`Add project`}
        </PlaceRow>
      ) : rows.length === 0 ? (
        <PlaceNote>
          <T>No matching projects.</T>
        </PlaceNote>
      ) : null}
    </>
  );
}
