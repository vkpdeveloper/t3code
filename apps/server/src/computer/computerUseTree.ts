import type * as Xa11y from "@crowecawcaw/xa11y";
import { diffArrays } from "diff";

type Element = Xa11y.Element;

const MAX_NODES = 900;
const MAX_DEPTH = 40;
const MAX_TEXT = 160;
// Each children() call is one native round trip; several in flight hide most of their latency.
const FETCH_CONCURRENCY = 8;
const MAX_CHANGE_LINES = 60;
// Containers that carry no name, value or action only add indentation.
const STRUCTURAL_ROLES = new Set([
  "group",
  "generic",
  "unknown",
  "filler",
  "panel",
  "section",
  "layered_pane",
  "split_pane",
  "layout_table",
  "layout_table_row",
  "layout_table_cell",
]);

// Line breaks stay visible as \n, so an agent can check multi-line text it typed.
export const clip = (text: string | null | undefined) => {
  const flat = (text ?? "")
    .trim()
    .replace(/\r\n?|\n/g, "\\n")
    .replace(/\s+/g, " ");
  return flat.length > MAX_TEXT ? `${flat.slice(0, MAX_TEXT - 1)}…` : flat;
};

export const read = <A>(get: () => A, fallback: A): A => {
  try {
    return get();
  } catch {
    return fallback;
  }
};

interface TreeNode {
  readonly element: Element;
  readonly children: TreeNode[];
}

/**
 * Reads up to MAX_NODES elements of a window breadth-first, so a long first panel cannot crowd
 * out the rest of the window. Throws when the window itself no longer answers.
 */
const fetchTree = async (window: Element) => {
  const root: TreeNode = { element: window, children: [] };
  const windowVisible = read(() => window.visible, true);
  let count = 1;
  let level = [root];
  for (let depth = 0; depth < MAX_DEPTH && level.length > 0; depth += 1) {
    const next: TreeNode[] = [];
    for (let start = 0; start < level.length; start += FETCH_CONCURRENCY) {
      if (count >= MAX_NODES) return { root, truncated: true };
      const batch = level.slice(start, start + FETCH_CONCURRENCY);
      const lists = await Promise.all(
        batch.map((node) =>
          node === root
            ? node.element.children()
            : node.element.children().catch(() => [] as Element[]),
        ),
      );
      for (const [index, node] of batch.entries()) {
        for (const child of lists[index] ?? []) {
          if (windowVisible && read(() => child.visible, true) === false) continue;
          if (count >= MAX_NODES) return { root, truncated: true };
          count += 1;
          const childNode: TreeNode = { element: child, children: [] };
          node.children.push(childNode);
          next.push(childNode);
        }
      }
    }
    level = next;
  }
  return { root, truncated: false };
};

/** One rendered element, before it has a ref. `key` is the line without its ref, which diffs compare. */
interface Draft {
  readonly element: Element;
  readonly indent: number;
  readonly role: string;
  readonly head: string;
  readonly tail: string;
  readonly key: string;
}

interface Line extends Draft {
  readonly ref: string;
}

const draftsOf = (root: TreeNode) => {
  const drafts: Draft[] = [];
  const visit = (node: TreeNode, indent: number) => {
    const element = node.element;
    const role = read(() => element.role, "element");
    const name = clip(read(() => element.name, null));
    const value = clip(read(() => element.value, null));
    const actions = read(() => element.actions, [] as string[]);
    const structural = STRUCTURAL_ROLES.has(role) && !name && !value && actions.length === 0;
    if (!structural) {
      const states = [
        read(() => element.focused, false) ? "focused" : "",
        read(() => element.enabled, true) ? "" : "disabled",
        read(() => element.checked, null) === null ? "" : `checked=${element.checked}`,
        read(() => element.selected, false) ? "selected" : "",
        read(() => element.expanded, null) === null
          ? ""
          : element.expanded
            ? "expanded"
            : "collapsed",
        read(() => element.editable, false) ? "editable" : "",
      ].filter(Boolean);
      const extraActions = actions.filter((action) => action !== "press" && action !== "focus");
      const head = `${role}${name ? ` "${name}"` : ""}`;
      const tail =
        (value && value !== name ? ` value="${value}"` : "") +
        (states.length > 0 ? ` (${states.join(", ")})` : "") +
        (actions.includes("press") ? " clickable" : "") +
        (extraActions.length > 0 ? ` actions=${extraActions.join(",")}` : "");
      drafts.push({ element, indent, role, head, tail, key: `${indent}|${head}|${tail}` });
    }
    for (const child of node.children) visit(child, structural ? indent : indent + 1);
  };
  visit(root, 0);
  return drafts;
};

/** A window's rendered elements and the refs that name them, which stay put across reads. */
export interface View {
  readonly lines: ReadonlyArray<Line>;
  readonly refs: ReadonlyMap<string, Element>;
  readonly nextRef: number;
  readonly truncated: boolean;
}

interface Change {
  readonly kind: "+" | "-" | "~";
  readonly line: Line;
}

/**
 * Reads the window again and lines it up with the last view: unchanged and changed elements keep
 * their refs, and new ones get numbers never used before, so an old ref cannot name a new element.
 */
export const readView = async (window: Element, previous: View | undefined) => {
  const { root, truncated } = await fetchTree(window);
  const drafts = draftsOf(root);
  const before = previous?.lines ?? [];
  let nextRef = previous?.nextRef ?? 1;
  const lines: Line[] = [];
  const changes: Change[] = [];
  let removed: Line[] = [];
  let added: Draft[] = [];
  // In one changed stretch, an element at the same depth with the same role is the same one changed.
  const settle = () => {
    let cursor = 0;
    const changed: Change[] = [];
    for (const draft of added) {
      const match = removed.findIndex(
        (line, index) =>
          index >= cursor && line.indent === draft.indent && line.role === draft.role,
      );
      const line =
        match === -1 ? { ...draft, ref: `e${nextRef++}` } : { ...draft, ref: removed[match]!.ref };
      if (match !== -1) {
        for (const gone of removed.slice(cursor, match)) changes.push({ kind: "-", line: gone });
        cursor = match + 1;
      }
      lines.push(line);
      changed.push({ kind: match === -1 ? "+" : "~", line });
    }
    for (const gone of removed.slice(cursor)) changes.push({ kind: "-", line: gone });
    changes.push(...changed);
    removed = [];
    added = [];
  };
  let oldIndex = 0;
  let newIndex = 0;
  for (const part of diffArrays(
    before.map((line) => line.key),
    drafts.map((draft) => draft.key),
  )) {
    const count = part.value.length;
    if (part.removed) {
      removed.push(...before.slice(oldIndex, oldIndex + count));
      oldIndex += count;
    } else if (part.added) {
      added.push(...drafts.slice(newIndex, newIndex + count));
      newIndex += count;
    } else {
      settle();
      for (let offset = 0; offset < count; offset += 1)
        lines.push({ ...drafts[newIndex + offset]!, ref: before[oldIndex + offset]!.ref });
      oldIndex += count;
      newIndex += count;
    }
  }
  settle();
  const view: View = {
    lines,
    refs: new Map(lines.map((line) => [line.ref, line.element])),
    nextRef,
    truncated,
  };
  return { view, changes };
};

export const renderView = (view: View) =>
  view.lines
    .map((line) => `${"  ".repeat(line.indent)}- ${line.head} [${line.ref}]${line.tail}`)
    .join("\n");

export const describeChanges = (changes: ReadonlyArray<Change>, view: View) => {
  if (changes.length === 0) return "No change in the window's elements.";
  const shown = changes
    .slice(0, MAX_CHANGE_LINES)
    .map(({ kind, line }) => `${kind} ${line.head} [${line.ref}]${line.tail}`);
  if (changes.length > MAX_CHANGE_LINES)
    shown.push(
      `${changes.length - MAX_CHANGE_LINES} more changes. Call computer_snapshot to see the whole window.`,
    );
  if (view.truncated) shown.push(`Changes past the first ${MAX_NODES} elements are not shown.`);
  return shown.join("\n");
};
