import { useAtomValue } from "@effect/atom-react";
import { executeAtomQuery, runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { PullRequestDetail, PullRequestChangeBreakdown } from "@t3tools/contracts/pullRequest";
import { isTestChangedFile } from "@t3tools/shared/changedFileKind";
import { msg, plural, part } from "gt-i18n";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useCallback, useMemo, useState } from "react";
import { useLocale, useMessages, type MessageResolver } from "../../i18n/messages.ts";
import type { DetailRoutes } from "../../routes.ts";
import {
  commandError,
  filesViewedReadsFamily,
  filesViewedReadsKey,
  formatQueryError,
  pullRequests,
} from "../../state/forge.ts";
import { preferencesAtom } from "../../state/preferences.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import {
  getCachedPullRequestDiffPages,
  retainPullRequestDiffPage,
  withWithheldFiles,
  type PullRequestDiffPage,
} from "../review/pullRequestDiffPages.ts";
import type { ReviewParsedDiff } from "../review/reviewModel.ts";

export type PullRequestParams = DetailRoutes["PullRequest"];

export function pullRequestTarget(params: PullRequestParams) {
  return {
    environmentId: params.environmentId,
    input: {
      projectId: params.projectId,
      repository: params.repository,
      number: params.number,
      ...(params.host ? { host: params.host } : {}),
    },
  };
}

const NO_PAGES: ReadonlyArray<PullRequestDiffPage> = [];
const NO_LOADS = new Map();

/**
 * The pull request's diff, page by page as `loadMore` asks, parsed into review files. Like
 * apps/mobile's usePullRequestDiff without commit diffs or loading withheld files one by one.
 */
export function usePullRequestDiff(params: PullRequestParams) {
  const m = useMessages();
  const locale = useLocale();
  const target = useMemo(() => pullRequestTarget(params), [params]);
  const key = JSON.stringify(target);
  const [state, setState] = useState<{
    readonly key: string;
    readonly cursor: string | null;
    readonly pages: ReadonlyArray<PullRequestDiffPage>;
  }>({ key, cursor: null, pages: NO_PAGES });
  const cursor = state.key === key ? state.cursor : null;
  const pageAtom = pullRequests.diff({
    ...target,
    input: { ...target.input, ...(cursor ? { cursor } : {}) },
  });
  const result = useAtomValue(pageAtom);
  const page = AsyncResult.getOrElse(result, () => null);
  const pages = useMemo(() => {
    const loaded = state.key === key ? state.pages : NO_PAGES;
    return page ? retainPullRequestDiffPage(loaded, cursor, page) : loaded;
  }, [cursor, key, page, state.key, state.pages]);
  if (state.key !== key || state.pages !== pages) setState({ key, cursor, pages });
  const ignoreWhitespace = useAtomValue(preferencesAtom, (p) => p.diffIgnoreWhitespace);
  const parsed = useMemo(() => {
    const diff = getCachedPullRequestDiffPages(pages, key, m, locale, ignoreWhitespace);
    return withWithheldFiles(diff, NO_LOADS, false, key, m, locale, ignoreWhitespace);
  }, [key, pages, m, locale, ignoreWhitespace]);
  const nextCursor = pages.at(-1)?.result.nextCursor ?? null;
  const pending = result.waiting || result._tag === "Initial";
  const error =
    result._tag === "Failure" && !result.waiting ? formatQueryError(result.cause) : null;
  /** `loadMore` leaves a failed page alone, so scrolling near it cannot loop on the failure. */
  const retry = useCallback(() => appAtomRegistry.refresh(pageAtom), [pageAtom]);
  const loadMore = useCallback(() => {
    if (nextCursor === null || nextCursor === cursor || pending || error !== null) return;
    setState({ key, cursor: nextCursor, pages });
  }, [cursor, error, key, nextCursor, pages, pending]);
  /** Resolves once the first page was read again, also when that failed. */
  const refresh = useCallback(async () => {
    setState({ key, cursor: null, pages: NO_PAGES });
    appAtomRegistry.refresh(pullRequests.diff(target));
    // The viewed marks shown beside these files may predate the change being reloaded.
    appAtomRegistry.refresh(pullRequests.filesViewed(target));
    await executeAtomQuery(appAtomRegistry, pullRequests.diff(target), {
      reportFailure: false,
      reportDefect: false,
    });
  }, [key, target]);
  return useMemo(
    () => ({
      parsed,
      /** Each loaded page's raw patch, for code excerpts. */
      pages,
      pending,
      error,
      nextCursor,
      loadMore,
      retry,
      refresh,
    }),
    [error, loadMore, nextCursor, pages, parsed, pending, refresh, retry],
  );
}

interface ViewedPress {
  readonly viewed: boolean;
  /** Completed reads when the write landed; unset while the write is in flight. */
  readonly readsAtWrite: number | undefined;
}

interface ViewedState {
  readonly key: string;
  readonly presses: ReadonlyMap<string, ViewedPress>;
  readonly error: string | null;
}

/** The host's viewed marks, with this screen's presses shown until the next read has them. */
export function usePullRequestFilesViewed(params: PullRequestParams, pr: PullRequestDetail | null) {
  const target = useMemo(() => pullRequestTarget(params), [params]);
  const supported = Boolean(pr?.capabilities.viewedFiles);
  const allowed = useAtomValue(pullRequests.setFilesViewed.permissionAtom(target.environmentId));
  const result = useAtomValue(pullRequests.filesViewed(target));
  const server = supported ? AsyncResult.getOrElse(result, () => null) : null;
  const key = filesViewedReadsKey(target);
  const reads = useAtomValue(filesViewedReadsFamily(key));
  const [state, setState] = useState<ViewedState>({ key, presses: new Map(), error: null });
  const presses = state.key === key ? state.presses : null;
  const error = state.key === key ? state.error : null;
  const toggledHere = useCallback((path: string) => presses?.has(path) ?? false, [presses]);
  const isViewed = useCallback(
    (path: string) => {
      const press = presses?.get(path);
      // A read completed by the time the write lands may predate it; the next one is the host's word.
      if (press && (press.readsAtWrite === undefined || press.readsAtWrite === reads))
        return press.viewed;
      return server?.files.some((file) => file.path === path && file.state === "viewed") ?? false;
    },
    [presses, reads, server],
  );
  const canToggle = supported && allowed && server !== null;
  const toggle = useCallback(
    async (path: string) => {
      if (!canToggle) return;
      const press: ViewedPress = { viewed: !isViewed(path), readsAtWrite: undefined };
      setState((current) => ({
        key,
        presses: new Map(current.key === key ? current.presses : []).set(path, press),
        error: null,
      }));
      const response = await runAtomCommand(
        appAtomRegistry,
        pullRequests.setFilesViewed,
        { ...target, input: { ...target.input, files: [{ path, viewed: press.viewed }] } },
        { reportFailure: false },
      );
      const failure = commandError(response);
      const readsAtWrite = appAtomRegistry.get(filesViewedReadsFamily(key));
      setState((current) => {
        // A newer press on this file owns its state; this reply is for an older one.
        if (current.key !== key || current.presses.get(path) !== press) return current;
        const next = new Map(current.presses);
        if (failure === null) next.set(path, { ...press, readsAtWrite });
        else next.delete(path);
        return { ...current, presses: next, error: failure ?? current.error };
      });
      appAtomRegistry.refresh(pullRequests.filesViewed(target));
    },
    [canToggle, isViewed, key, target],
  );
  return useMemo(
    () => ({ supported: supported && allowed, canToggle, isViewed, toggledHere, toggle, error }),
    [allowed, canToggle, error, isViewed, supported, toggle, toggledHere],
  );
}

function keepFiles(parsed: ReviewParsedDiff, keep: (path: string) => boolean): ReviewParsedDiff {
  if (parsed.kind !== "files") return parsed;
  const files = parsed.files.filter((file) => keep(file.path));
  if (files.length === parsed.files.length) return parsed;
  return {
    ...parsed,
    files,
    fileCount: files.length,
    additions: files.reduce((total, file) => total + file.additions, 0),
    deletions: files.reduce((total, file) => total + file.deletions, 0),
  };
}

export function withoutTestFiles(parsed: ReviewParsedDiff, hide: boolean): ReviewParsedDiff {
  return hide ? keepFiles(parsed, (path) => !isTestChangedFile(path)) : parsed;
}

/**
 * apps/mobile keeps these two choices in its preferences; here they hold for the session, shared
 * by the overview, the file list and the diff.
 */
const fileFilterAtom = Atom.make({ hideTestFiles: false, hideViewedFiles: false }).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:pull-request-file-filter"),
);

export function setPullRequestFileFilter(
  changes: Partial<{ readonly hideTestFiles: boolean; readonly hideViewedFiles: boolean }>,
) {
  appAtomRegistry.set(fileFilterAtom, { ...appAtomRegistry.get(fileFilterAtom), ...changes });
}

const PATH_SEPARATOR = "\0";

/**
 * apps/mobile's usePullRequestFileFilter: hides test files and, where the host marks files
 * viewed, viewed ones. `includePath` and `keptPaths` stay shown whatever the filters say.
 */
export function usePullRequestFileFilter(
  parsed: ReviewParsedDiff,
  viewed: ReturnType<typeof usePullRequestFilesViewed>,
  includePath?: string,
  keptPaths: ReadonlyArray<string> = [],
) {
  const choice = useAtomValue(fileFilterAtom);
  const { hideTestFiles } = choice;
  const hideViewedFiles = viewed.supported && choice.hideViewedFiles;
  const withoutTests = useMemo(
    () =>
      hideTestFiles
        ? keepFiles(parsed, (path) => path === includePath || !isTestChangedFile(path))
        : parsed,
    [parsed, hideTestFiles, includePath],
  );
  const viewedPaths =
    withoutTests.kind === "files" && viewed.supported
      ? withoutTests.files.map((file) => file.path).filter(viewed.isViewed)
      : [];
  // Files marked here stay until the screen closes, so marking one never pulls it out from under you.
  const hiddenViewedPaths = hideViewedFiles
    ? viewedPaths.filter(
        (path) => path !== includePath && !keptPaths.includes(path) && !viewed.toggledHere(path),
      )
    : [];
  // A string key keeps the same diff object while the hidden set holds, so native rows aren't rebuilt.
  const hiddenViewedKey = hiddenViewedPaths.join(PATH_SEPARATOR);
  const visible = useMemo(() => {
    if (!hiddenViewedKey) return withoutTests;
    const hidden = new Set(hiddenViewedKey.split(PATH_SEPARATOR));
    return keepFiles(withoutTests, (path) => !hidden.has(path));
  }, [withoutTests, hiddenViewedKey]);
  const hiddenCount =
    parsed.kind === "files" && withoutTests.kind === "files"
      ? parsed.fileCount - withoutTests.fileCount
      : 0;
  const viewedCount = viewedPaths.length;
  const hiddenViewedCount = hiddenViewedPaths.length;
  const canHideViewedFiles = viewed.supported && (viewedCount > 0 || hideViewedFiles);
  // Stable while nothing changes, so the native lists that read it aren't handed new rows.
  return useMemo(
    () => ({
      parsed: visible,
      hideTestFiles,
      hideViewedFiles,
      hiddenCount,
      viewedCount,
      hiddenViewedCount,
      canHideViewedFiles,
      toggle: () => setPullRequestFileFilter({ hideTestFiles: !hideTestFiles }),
      showAll: () => setPullRequestFileFilter({ hideTestFiles: false }),
      toggleViewedFiles: () => setPullRequestFileFilter({ hideViewedFiles: !hideViewedFiles }),
      showViewedFiles: () => setPullRequestFileFilter({ hideViewedFiles: false }),
    }),
    [
      visible,
      hideTestFiles,
      hideViewedFiles,
      hiddenCount,
      viewedCount,
      hiddenViewedCount,
      canHideViewedFiles,
    ],
  );
}

export type PullRequestFileFilter = ReturnType<typeof usePullRequestFileFilter>;

/** apps/mobile's describeFiles: what the list shows, and what the filters hide. */
export function describeChangedFiles(
  parsed: Extract<ReviewParsedDiff, { readonly kind: "files" }>,
  filter: PullRequestFileFilter,
  viewedSupported: boolean,
  resolve: MessageResolver,
) {
  const count = parsed.fileCount;
  return [
    filter.hiddenCount || filter.hiddenViewedCount
      ? resolve(
          msg`${plural({ count }, { one: part`${{ count }} visible file`, other: part`${{ count }} visible files` })}`,
        )
      : resolve(
          msg`${plural({ count }, { one: part`${{ count }} changed file`, other: part`${{ count }} changed files` })}`,
        ),
    !viewedSupported
      ? null
      : filter.hideViewedFiles
        ? resolve(
            msg`${plural({ count: filter.hiddenViewedCount }, { one: part`${{ count: filter.hiddenViewedCount }} viewed file hidden`, other: part`${{ count: filter.hiddenViewedCount }} viewed files hidden` })}`,
          )
        : resolve(
            msg`${plural({ count: filter.viewedCount }, { one: part`${{ count: filter.viewedCount }} viewed`, other: part`${{ count: filter.viewedCount }} viewed` })}`,
          ),
    filter.hideTestFiles
      ? resolve(
          msg`${plural({ count: filter.hiddenCount }, { one: part`${{ count: filter.hiddenCount }} test file hidden`, other: part`${{ count: filter.hiddenCount }} test files hidden` })}`,
        )
      : resolve(msg("Test files included")),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** apps/mobile's "Review files" menu choices, for a native filter menu. */
export function fileFilterMenuItems(
  filter: Pick<PullRequestFileFilter, "hideTestFiles" | "hideViewedFiles" | "canHideViewedFiles">,
  resolve: MessageResolver,
) {
  const group = resolve(msg("Review files"));
  return [
    {
      id: "hide-tests",
      title: resolve(msg("Hide test files")),
      systemImage: "line.3.horizontal.decrease",
      group,
      on: filter.hideTestFiles,
    },
    ...(filter.canHideViewedFiles
      ? [
          {
            id: "hide-viewed",
            title: resolve(msg("Hide viewed files")),
            systemImage: "eye.slash",
            group,
            on: filter.hideViewedFiles,
          },
        ]
      : []),
  ];
}

const BREAKDOWN_LABELS = {
  code: msg({ context: "kind of changed file" })`Code`,
  tests: msg({ context: "kind of changed file" })`Tests`,
  mocks: msg({ context: "kind of changed file" })`Mocks`,
  generated: msg({ context: "kind of changed file" })`Generated`,
  docs: msg({ context: "kind of changed file" })`Docs`,
} satisfies Record<keyof NonNullable<PullRequestChangeBreakdown>, unknown>;

/** apps/mobile's ChangeBreakdownLine: lines changed per kind of file, skipping untouched kinds. */
export function changeBreakdownLine(
  breakdown: NonNullable<PullRequestChangeBreakdown>,
  resolve: MessageResolver,
) {
  return (Object.keys(BREAKDOWN_LABELS) as Array<keyof typeof BREAKDOWN_LABELS>)
    .flatMap((kind) => {
      const { additions, deletions } = breakdown[kind];
      return additions === 0 && deletions === 0
        ? []
        : [
            `${resolve(BREAKDOWN_LABELS[kind])} +${additions.toLocaleString()} −${deletions.toLocaleString()}`,
          ];
    })
    .join(" · ");
}
