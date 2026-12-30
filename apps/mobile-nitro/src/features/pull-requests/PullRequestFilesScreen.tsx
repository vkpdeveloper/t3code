import { useAtomValue } from "@effect/atom-react";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { msg } from "gt-i18n";
import { createContext, useContext, useEffect, useMemo, useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import {
  ListDataSource,
  List,
  type ListItem,
  type ListRenderers,
  Text,
  View,
} from "nitro-ui-renderer";
import { useMessages } from "../../i18n/messages.ts";
import type { DetailRoutes } from "../../routes.ts";
import { usePullRefresh } from "../../lib/usePullRefresh.ts";
import { pullRequests } from "../../state/forge.ts";
import { fileIconName, Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useDiffCountColors } from "../review/useDiffColors.ts";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { ForgeListRetryRow } from "../forge/ForgeListRow.tsx";
import { ListMessage, TextButton } from "../forge/ForgeUI.tsx";
import type { ReviewRenderableFile } from "../review/reviewModel.ts";
import { usePullRequestReviewDraft } from "../../state/pullRequestReviewDrafts.ts";
import {
  pullRequestTarget,
  usePullRequestDiff,
  usePullRequestFilesViewed,
  describeChangedFiles,
  fileFilterMenuItems,
  usePullRequestFileFilter,
} from "./pullRequestDiff.ts";
import { SkeletonBar } from "./PullRequestUI.tsx";
import { useSafeArea } from "../../ui/safeArea.ts";

type Rows = {
  summary: { readonly text: string };
  directory: { readonly directory: string; readonly collapsed: boolean };
  file: {
    readonly file: ReviewRenderableFile;
    readonly viewed: boolean;
    readonly selected: boolean;
  };
  more: { readonly busy: boolean; readonly error: string | null };
  show: { readonly label: string; readonly kind: "viewed" | "tests" };
  message: {
    readonly icon: string;
    readonly title: string;
    readonly detail: string;
    readonly failed?: boolean;
  };
  skeleton: { readonly index: number };
};

type Actions = {
  readonly openFile: (path: string) => void;
  readonly toggleDirectory: (directory: string) => void;
  readonly loadMore: () => void;
  readonly retry: () => void;
  readonly show: (kind: Rows["show"]["kind"]) => void;
};

const ActionsContext = createContext<Actions>({
  openFile: () => {},
  toggleDirectory: () => {},
  loadMore: () => {},
  retry: () => {},
  show: () => {},
});

function fileDirectory(path: string) {
  const separator = path.lastIndexOf("/");
  return separator < 0 ? "" : path.slice(0, separator);
}

function FileRow(props: Rows["file"]) {
  const theme = useTheme();
  const diffColors = useDiffCountColors();
  const m = useMessages();
  const actions = useContext(ActionsContext);
  const { file } = props;
  return (
    <Pressable
      onPress={() => actions.openFile(file.path)}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 12,
        minHeight: 52,
        marginLeft: 8,
        marginRight: 8,
        paddingLeft: 28,
        paddingRight: 8,
        paddingTop: 8,
        paddingBottom: 8,
      }}
      style={{
        background: props.selected ? theme.splitSelection : theme.screenClear,
        cornerRadius: 10,
        cornerCurve: "continuous",
      }}
    >
      <Icon name={fileIconName(file.path)} size={20} color={theme.iconMuted} />
      <View layout={{ flex: 1, gap: 2 }}>
        <Text fontSize={15} fontWeight="medium" color={theme.foreground} numberOfLines={2}>
          {file.path.split("/").at(-1) ?? file.path}
        </Text>
        {file.previousPath ? (
          <Text fontSize={12} color={theme.secondary} numberOfLines={1} iosRenderer="label">
            {m(msg`Renamed from ${{ path: file.previousPath }}`)}
          </Text>
        ) : null}
      </View>
      <Text
        fontSize={13}
        fontWeight="semibold"
        color={diffColors.added}
      >{`+${file.additions}`}</Text>
      <Text
        fontSize={13}
        fontWeight="semibold"
        color={diffColors.removed}
      >{`−${file.deletions}`}</Text>
      {props.viewed ? <Icon name="checkmark.circle.fill" size={17} color={theme.online} /> : null}
      <Icon name="chevron.right" size={12} color={theme.tertiary} />
    </Pressable>
  );
}

function DirectoryRow(props: Rows["directory"]) {
  const theme = useTheme();
  const m = useMessages();
  const actions = useContext(ActionsContext);
  return (
    <Pressable
      onPress={() => actions.toggleDirectory(props.directory)}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        minHeight: MIN_TOUCH_TARGET,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 12,
        paddingBottom: 4,
      }}
    >
      <Icon
        name={props.collapsed ? "chevron.right" : "chevron.down"}
        size={11}
        color={theme.tertiary}
      />
      <Icon name="folder" size={15} color={theme.secondary} />
      <Text fontSize={13} color={theme.secondary} numberOfLines={2} layout={{ flex: 1 }}>
        {props.directory || m(msg("Repository root"))}
      </Text>
    </Pressable>
  );
}

function LoadMore(props: Rows["more"]) {
  const actions = useContext(ActionsContext);
  const m = useMessages();
  return props.error === null ? (
    <TextButton label={m(msg("Load more files"))} busy={props.busy} onPress={actions.loadMore} />
  ) : (
    <ForgeListRetryRow error={props.error} onRetry={actions.retry} />
  );
}

function ShowFiles(props: Rows["show"]) {
  const actions = useContext(ActionsContext);
  return <TextButton label={props.label} onPress={() => actions.show(props.kind)} />;
}

function MessageRow({ failed, ...message }: Rows["message"]) {
  const { retry } = useContext(ActionsContext);
  return <ListMessage {...message} onRetry={failed === true ? retry : undefined} />;
}

/** A file row's shape while the first page loads; static, so it never repaints. */
function SkeletonRow(props: Rows["skeleton"]) {
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 12,
        height: 52,
        paddingLeft: 36,
        paddingRight: 16,
      }}
    >
      <SkeletonBar width={20} height={20} />
      <SkeletonBar width={[180, 120, 210, 150][props.index % 4]!} height={12} />
      <View layout={{ flex: 1 }} />
      <SkeletonBar width={44} height={10} />
    </View>
  );
}

const SKELETON_ROWS = Array.from({ length: 8 }, (_, index) => ({
  type: "skeleton" as const,
  key: `skeleton:${index}`,
  data: { index },
}));

const renderers: ListRenderers<Rows> = {
  summary: ({ item }) => <Summary text={item.data.text} />,
  directory: ({ item }) => <DirectoryRow {...item.data} />,
  file: ({ item }) => <FileRow {...item.data} />,
  more: ({ item }) => <LoadMore {...item.data} />,
  show: ({ item }) => <ShowFiles {...item.data} />,
  message: ({ item }) => <MessageRow {...item.data} />,
  skeleton: ({ item }) => <SkeletonRow {...item.data} />,
};

function Summary(props: { readonly text: string }) {
  const theme = useTheme();
  return (
    <Text
      fontSize={13}
      color={theme.secondary}
      numberOfLines={0}
      layout={{ paddingLeft: 16, paddingRight: 16, paddingTop: 8 }}
    >
      {props.text}
    </Text>
  );
}

/**
 * The changed-files list in the inspector beside the PR and its diff. The diff steers it so pushing
 * or popping between them keeps the same list.
 */
export interface PullRequestFilesInspector {
  readonly params: DetailRoutes["PullRequest"];
  /** The diff's loaded pages, so a file the list shows is one the diff can scroll to. */
  readonly diff?: ReturnType<typeof usePullRequestDiff>;
  readonly selectedPath?: string | null;
  readonly onSelectPath?: (path: string) => void;
}

/** apps/mobile's PullRequestFiles: the changed files by directory, each opening the diff there. */
export function PullRequestFilesScreen(props?: { readonly inspector?: PullRequestFilesInspector }) {
  const theme = useTheme();
  const m = useMessages();
  const insets = useSafeArea("left", "right");
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const routeParams = useRoute().params as DetailRoutes["PullRequestFiles"];
  const inspector = props?.inspector;
  const params = inspector?.params ?? routeParams;
  const detail = AsyncResult.getOrElse(
    useAtomValue(pullRequests.detail(pullRequestTarget(params))),
    () => null,
  );
  const ownDiff = usePullRequestDiff(params);
  const diff = inspector?.diff ?? ownDiff;
  const pull = usePullRefresh(diff.refresh);
  const viewed = usePullRequestFilesViewed(params, detail);
  const reviewDraft = usePullRequestReviewDraft(params);
  const filter = usePullRequestFileFilter(
    diff.parsed,
    viewed,
    undefined,
    reviewDraft.draft.comments.map((comment) => comment.path),
  );
  const selectedPath = inspector?.selectedPath ?? null;
  const onSelectPath = inspector?.onSelectPath;
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const parsed = filter.parsed;
  const [rows] = useState(
    () =>
      new ListDataSource<Rows>({
        isContentEqualByType: {
          summary: (left, right) => left.data.text === right.data.text,
          directory: (left, right) =>
            left.data.directory === right.data.directory &&
            left.data.collapsed === right.data.collapsed,
          file: (left, right) =>
            left.data.file === right.data.file &&
            left.data.viewed === right.data.viewed &&
            left.data.selected === right.data.selected,
          more: (left, right) =>
            left.data.busy === right.data.busy && left.data.error === right.data.error,
          show: (left, right) =>
            left.data.label === right.data.label && left.data.kind === right.data.kind,
          message: (left, right) =>
            left.data.icon === right.data.icon &&
            left.data.title === right.data.title &&
            left.data.detail === right.data.detail &&
            left.data.failed === right.data.failed,
          skeleton: (left, right) => left.data.index === right.data.index,
        },
      }),
  );
  const actions: Actions = useMemo(
    () => ({
      openFile: (path) =>
        onSelectPath ? onSelectPath(path) : navigation.push("PullRequestDiff", { ...params, path }),
      toggleDirectory: (directory) =>
        setCollapsed((current) => {
          const next = new Set(current);
          if (!next.delete(directory)) next.add(directory);
          return next;
        }),
      loadMore: diff.loadMore,
      retry: diff.retry,
      show: (kind) => (kind === "viewed" ? filter.showViewedFiles() : filter.showAll()),
    }),
    [diff.loadMore, diff.retry, filter, navigation, params, onSelectPath],
  );

  // The native List owns its rows outside React.
  useEffect(() => {
    if (parsed.kind !== "files") {
      if (diff.pending) {
        rows.replaceData(SKELETON_ROWS);
        return;
      }
      rows.replaceData([
        {
          type: "message",
          key: "message",
          data: diff.error
            ? {
                icon: "exclamationmark.triangle",
                title: m(msg("Couldn't load files")),
                detail: diff.error,
                failed: true,
              }
            : { icon: "doc", title: m(msg("No text changes")), detail: "" },
        },
      ]);
      return;
    }
    const summary = `${describeChangedFiles(parsed, filter, viewed.supported, m)} · +${parsed.additions} −${parsed.deletions}`;
    const items: Array<ListItem<Rows>> = [
      { type: "summary", key: "summary", data: { text: viewed.error ?? summary } },
    ];
    if (parsed.files.length === 0 && filter.hiddenViewedCount > 0) {
      items.push(
        {
          type: "message",
          key: "hidden",
          data: {
            icon: "eye.slash",
            title: diff.nextCursor
              ? m(msg("No unviewed files loaded yet"))
              : m(msg("All files are hidden")),
            detail: m(msg("Viewed files are hidden from this review.")),
          },
        },
        { type: "show", key: "show", data: { label: m(msg("Show viewed files")), kind: "viewed" } },
      );
    } else if (parsed.files.length === 0 && filter.hiddenCount > 0) {
      items.push(
        {
          type: "message",
          key: "hidden",
          data: {
            icon: "line.3.horizontal.decrease",
            title: diff.nextCursor
              ? m(msg("No non-test files loaded yet"))
              : m(msg("Only test files changed")),
            detail: m(msg("Test files are hidden from this review.")),
          },
        },
        { type: "show", key: "show", data: { label: m(msg("Show test files")), kind: "tests" } },
      );
    }
    parsed.files.forEach((file, index) => {
      const directory = fileDirectory(file.path);
      if (index === 0 || directory !== fileDirectory(parsed.files[index - 1]!.path)) {
        items.push({
          type: "directory",
          key: `directory:${directory}:${index}`,
          data: { directory, collapsed: collapsed.has(directory) },
        });
      }
      if (!collapsed.has(directory)) {
        items.push({
          type: "file",
          key: file.id,
          data: { file, viewed: viewed.isViewed(file.path), selected: file.path === selectedPath },
        });
      }
    });
    if (diff.nextCursor !== null) {
      items.push({ type: "more", key: "more", data: { busy: diff.pending, error: diff.error } });
    }
    if (parsed.notice)
      items.push({ type: "summary", key: "notice", data: { text: parsed.notice } });
    rows.replaceData(items);
  }, [
    parsed,
    diff.error,
    diff.pending,
    diff.nextCursor,
    collapsed,
    filter,
    selectedPath,
    rows,
    viewed,
    m,
  ]);

  return (
    <ActionsContext.Provider value={actions}>
      <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
        <NavigationBar
          {...(inspector === undefined ? {} : { title: { text: m(msg("Files changed")) } })}
          filters={{
            items: fileFilterMenuItems(filter, m),
            onSelect: (id) => (id === "hide-viewed" ? filter.toggleViewedFiles() : filter.toggle()),
          }}
        />
        <List
          dataSource={rows}
          renderers={renderers}
          estimatedItemSize={52}
          contentPadding={{
            left: insets.left,
            right: insets.right,
            bottom: 16,
          }}
          refreshControl={pull}
          layout={{ flex: 1 }}
        />
      </View>
    </ActionsContext.Provider>
  );
}
