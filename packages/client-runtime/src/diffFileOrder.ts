import { classifyChangedFile } from "@t3tools/shared/changedFileKind";

/** Source files, then tests, then generated files. */
function reviewTier(path: string): number {
  // Build output and snapshots go last even when the breakdown counts them as code or test fixtures.
  if (/(?:^|\/)(?:__snapshots__|dist|build|vendor)\/|\.snap$/u.test(path)) return 2;
  const kind = classifyChangedFile(path);
  if (kind === "generated") return 2;
  return kind === "tests" || kind === "mocks" ? 1 : 0;
}

/** Keeps each directory's files together, in the order each entry first appears. */
function groupByDirectory<F>(files: ReadonlyArray<F>, pathOf: (file: F) => string, depth = 0): F[] {
  const groups = new Map<string, F[]>();
  for (const file of files) {
    const segments = pathOf(file).split("/");
    const key = `${segments[depth]}${segments.length > depth + 1 ? "/" : ""}`;
    const group = groups.get(key);
    if (group) group.push(file);
    else groups.set(key, [file]);
  }
  return [...groups].flatMap(([key, group]) =>
    key.endsWith("/") ? groupByDirectory(group, pathOf, depth + 1) : group,
  );
}

/**
 * Review order shared by every client: source, then tests, then generated files, each by path, with
 * every directory kept together so the list matches a file tree. It reads paths only, never imports.
 */
export function orderDiffFilesForReview<F>(
  files: ReadonlyArray<F>,
  pathOf: (file: F) => string,
): ReadonlyArray<F> {
  const ranked = files.map((file) => {
    const path = pathOf(file);
    return { file, path, tier: reviewTier(path) };
  });
  ranked.sort((left, right) => left.tier - right.tier || left.path.localeCompare(right.path));
  return groupByDirectory(
    ranked.map(({ file }) => file),
    pathOf,
  );
}

/** One line for a file where only its start is sure to be seen: the name, then its folder. */
export function fileNameFirst(path: string): string {
  const nameStart = path.lastIndexOf("/") + 1;
  return nameStart > 0 ? `${path.slice(nameStart)} · ${path.slice(0, nameStart - 1)}` : path;
}

/**
 * A native diff header draws `filePath` on one line and cuts its end, so the drawn text starts with
 * the file's name. Only for rows handed to the native view: every lookup needs the real path.
 */
export function rowsWithFileNameFirst<
  Row extends {
    readonly kind: string;
    readonly filePath?: string;
    readonly previousPath?: string | null;
  },
>(rows: ReadonlyArray<Row>): ReadonlyArray<Row> {
  return rows.map((row) => {
    if (row.kind !== "file" || !row.filePath) return row;
    const named = fileNameFirst(row.filePath);
    const renamed = row.previousPath && row.previousPath !== row.filePath;
    return {
      ...row,
      filePath: renamed ? `${named} ← ${row.previousPath}` : named,
      previousPath: null,
    };
  });
}
