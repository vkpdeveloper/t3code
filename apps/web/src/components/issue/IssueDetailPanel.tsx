import { RegistryContext, useAtomValue } from "@effect/atom-react";
import { issueEventSentence, issueWriteAccess } from "@t3tools/client-runtime/issue-presentation";
import { createIssueCommentPager } from "@t3tools/client-runtime/state/issues";
import { workflowRunsAboutIssue } from "@t3tools/client-runtime/workflows";
import {
  issueAssigneeSelection,
  issueAssigneeSearchView,
  issueAssigneesAfterPicks,
  issueLabelsAfterPicks,
  issuePicksAfterFailedWrite,
  issuePicksFor,
  issueWriteAfterPicks,
  matchingIssueLabels,
  noIssuePicks,
} from "@t3tools/client-runtime/issue-selection";
import { isSelected, toggleSelection } from "@t3tools/client-runtime/pull-request-selection";
import { sourceControlClients } from "@t3tools/client-runtime/source-control-clients";
import { executeAtomQuery, squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type {
  IssueAssigneeCandidate,
  IssueComment,
  IssueDetail,
  IssueEvent,
  IssueEventReference,
  IssueLabelCandidate,
  IssueLinkedPullRequest,
  IssueListEntry,
  IssueRef,
  IssueState,
} from "@t3tools/contracts/issue";
import type { PullRequestRef } from "@t3tools/contracts/pullRequest";
import { formatCount } from "@t3tools/shared/usageFormat";
import {
  CheckIcon,
  ChevronDownIcon,
  ExternalLinkIcon,
  TagIcon,
  UserPlusIcon,
  UsersIcon,
  CalendarIcon,
  CircleDotIcon,
  CopyIcon,
  FlagIcon,
  PaperclipIcon,
} from "~/lib/icons";
import { msg, T, useGT, useMessages, Var } from "gt-react";
import { useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { RefreshIcon } from "~/components/ui/refresh-icon";
import { preloadPullRequestDetailPanel } from "~/components/chat/rightPanelSurfacePreload";
import { useFormattingLocale } from "~/i18n/I18nProvider";
import { issueEnvironment, refreshIssueLists } from "~/state/issues";
import { useIssueStateOf, useMoveIssue } from "~/state/issueMoves";
import { useCopyToClipboard } from "~/hooks/useCopyToClipboard";
import { useProjects } from "~/state/entities";
import { useEnvironmentQuery } from "~/state/query";
import { useDebouncedValue } from "~/state/queries";
import { useOpenLink } from "~/browser/useOpenLink";
import { useAtomCommand } from "~/state/use-atom-command";
import { RelativeTime } from "~/components/RelativeTime";
import { Alert, AlertDescription, AlertTitle } from "../ui/alert";
import { Button, InlineButton } from "../ui/button";
import { Input } from "../ui/input";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { cn } from "~/lib/utils";
import { textDirection } from "~/textDirection";
import { LRUCache } from "~/lib/lruCache";
import { PullRequestMetaRow, PullRequestSection } from "../pullRequest/PullRequestSummaryTab";
import { holdScrollTop } from "../pullRequest/holdLinkedNodeInView";
import { toastManager } from "../ui/toast";
import { PullRequestCandidatePicker } from "../pullRequest/PullRequestCandidatePicker";
import { PullRequestDetailTitleRow } from "../pullRequest/PullRequestDetailLayout";
import { PullRequestEditButton } from "../pullRequest/PullRequestEditButton";
import {
  PullRequestMarkdown,
  PullRequestMarkdownContext,
  PullRequestMarkdownPanelContext,
} from "../pullRequest/PullRequestMarkdown";
import { PullRequestMarkdownEditor } from "../pullRequest/PullRequestMarkdownEditor";
import type { PullRequestCompletionScope } from "../pullRequest/PullRequestMarkdownTextarea";
import { readableFailure } from "../pullRequest/pullRequestDetail.logic";
import { pullRequestLabelColor } from "../pullRequest/pullRequestList.logic";
import {
  PullRequestActorLabel,
  PullRequestLabelChip,
  PullRequestMetaLine,
  PullRequestStateGlyph,
} from "../pullRequest/pullRequestPresentation";
import { IssueCommentCard, IssueReactionBar } from "./IssueCommentCard";
import { IssueCommentComposer } from "./IssueCommentComposer";
import { IssueDetailGhost } from "./IssueDetailGhost";
import { IssueStartThreadMenu } from "./IssueStartThreadMenu";
import { IssueThreadLinks } from "./IssueThreadLinks";
import { WorkflowRunsAbout } from "../workflows/WorkflowRunsAbout";
import { PullRequestsUnavailableState } from "../pullRequest/PullRequestsUnavailableState";
import {
  IssueGlyph,
  issueTrackerPresentation,
  issueStatePresentation,
  IssuePriorityLabel,
  issueDayRange,
} from "./issuePresentation";

function IssueLabelPicker({
  environmentId,
  reference,
  detail,
  allowed,
  disabledReason,
}: {
  environmentId: EnvironmentId;
  reference: IssueRef;
  detail: IssueDetail;
  allowed: boolean;
  disabledReason: string;
}) {
  const m = useMessages();
  const gt = useGT();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [picks, setPicks] = useState(noIssuePicks<IssueLabelCandidate>);
  const current = issuePicksFor(picks, detail, open);
  const draft = current.draft;
  const candidatesQuery = useEnvironmentQuery(
    open ? issueEnvironment.candidates({ environmentId, input: reference }) : null,
  );
  const update = useAtomCommand(issueEnvironment.update, { reportFailure: false });
  const applied = new Set(detail.labels.map((label) => label.name));
  const candidates = matchingIssueLabels(candidatesQuery.data?.labels ?? [], query);
  const onOpenChange = (nextOpen: boolean) => {
    setOpen(nextOpen);
    if (nextOpen) {
      // Picks made against an older read are not this picker's any more.
      setPicks(issuePicksFor(picks, detail, false));
      return;
    }
    const labels = issueWriteAfterPicks(
      issueLabelsAfterPicks(detail, draft),
      detail.labels.map((label) => label.name),
      current.written,
    );
    if (labels === null) return;
    const sent = { ...current, written: labels };
    setPicks(sent);
    void update({ environmentId, input: { ...reference, labels } }).then((result) => {
      if (result._tag !== "Failure") {
        refreshIssueLists(environmentId);
        return;
      }
      setPicks((latest) => issuePicksAfterFailedWrite(latest, sent));
      toastManager.add({
        type: "error",
        title: m(msg("Could not change labels")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          m(msg("The tracker refused it.")),
        ),
      });
    });
  };
  return (
    <PullRequestCandidatePicker
      icon={<TagIcon className="size-3.5" />}
      label={gt`Change labels`}
      allowed={allowed}
      disabledReason={disabledReason}
      open={open}
      onOpenChange={onOpenChange}
      query={query}
      onQueryChange={setQuery}
      searchLabel={gt`Search labels`}
      isPending={candidatesQuery.isPending && candidatesQuery.data === null}
      error={candidatesQuery.data === null ? candidatesQuery.error : null}
      candidates={candidates}
      emptyLabel={gt`This tracker has no labels.`}
      noMatchLabel={gt`No label matches that.`}
      errorLabel={gt`The labels could not be read.`}
      truncated={candidatesQuery.data?.truncated === true}
      truncatedLabel={gt`More labels exist than are listed here.`}
      candidateKey={(candidate) => candidate.name}
      onSelect={(candidate) =>
        setPicks({
          ...current,
          draft: toggleSelection(draft, candidate.name, candidate, applied.has(candidate.name)),
        })
      }
    >
      {(candidate) => {
        const dot = pullRequestLabelColor(candidate.color);
        return (
          <>
            <span
              aria-hidden
              className="size-2 shrink-0 rounded-full bg-muted-foreground"
              {...(dot ? { style: { backgroundColor: dot } } : {})}
            />
            <span className="min-w-0 flex-1 truncate" dir={textDirection(candidate.name)}>
              {candidate.name}
              {candidate.description ? (
                <span className="text-muted-foreground">
                  {" "}
                  · <bdi dir={textDirection(candidate.description)}>{candidate.description}</bdi>
                </span>
              ) : null}
            </span>
            {isSelected(draft, candidate.name, applied.has(candidate.name)) ? (
              <CheckIcon
                aria-label={gt({ context: "label is applied to the issue" })`Applied`}
                className="size-3.5 shrink-0"
              />
            ) : null}
          </>
        );
      }}
    </PullRequestCandidatePicker>
  );
}

function IssueAssigneePicker({
  environmentId,
  reference,
  detail,
  allowed,
  disabledReason,
}: {
  environmentId: EnvironmentId;
  reference: IssueRef;
  detail: IssueDetail;
  allowed: boolean;
  disabledReason: string;
}) {
  const m = useMessages();
  const gt = useGT();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [picks, setPicks] = useState(noIssuePicks<IssueAssigneeCandidate>);
  const current = issuePicksFor(picks, detail, open);
  const draft = current.draft;
  const candidatesQuery = useEnvironmentQuery(
    open ? issueEnvironment.candidates({ environmentId, input: reference }) : null,
  );
  const debouncedQuery = useDebouncedValue(query.trim(), 250);
  const searchable = candidatesQuery.data?.assigneeSearch === true;
  const hostQuery = searchable && debouncedQuery.length > 0 ? debouncedQuery : null;
  const search = useEnvironmentQuery(
    open && hostQuery !== null
      ? issueEnvironment.candidates({ environmentId, input: { ...reference, query: hostQuery } })
      : null,
  );
  const view = issueAssigneeSearchView({
    detail,
    loaded: candidatesQuery.data?.assignees ?? null,
    searchable,
    query,
    debouncedQuery,
    search,
  });
  const update = useAtomCommand(issueEnvironment.update, { reportFailure: false });
  const candidates = view.candidates;
  const selection = issueAssigneeSelection(detail, draft);
  const onOpenChange = (nextOpen: boolean) => {
    setOpen(nextOpen);
    if (nextOpen) {
      // Picks made against an older read are not this picker's any more.
      setPicks(issuePicksFor(picks, detail, false));
      return;
    }
    const assignees = issueWriteAfterPicks(
      issueAssigneesAfterPicks(detail, draft),
      detail.assignees.map((actor) => actor.login),
      current.written,
    );
    if (assignees === null) return;
    const sent = { ...current, written: assignees };
    setPicks(sent);
    void update({ environmentId, input: { ...reference, assignees } }).then((result) => {
      if (result._tag !== "Failure") {
        refreshIssueLists(environmentId);
        return;
      }
      setPicks((latest) => issuePicksAfterFailedWrite(latest, sent));
      toastManager.add({
        type: "error",
        title: m(msg("Could not change assignees")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          m(msg("The tracker refused it.")),
        ),
      });
    });
  };
  return (
    <PullRequestCandidatePicker
      icon={<UserPlusIcon className="size-3.5" />}
      label={gt`Change assignees`}
      allowed={allowed}
      disabledReason={disabledReason}
      open={open}
      onOpenChange={onOpenChange}
      query={query}
      onQueryChange={setQuery}
      searchLabel={gt`Search people`}
      isPending={(candidatesQuery.isPending && candidatesQuery.data === null) || view.pending}
      error={candidatesQuery.data === null ? candidatesQuery.error : view.error}
      candidates={candidates}
      emptyLabel={gt`Nobody can be assigned here.`}
      noMatchLabel={gt`Nobody matches that.`}
      errorLabel={gt`The people could not be read.`}
      truncated={candidatesQuery.data?.truncated === true}
      truncatedLabel={gt`More people exist than are listed here.`}
      candidateKey={(candidate) => candidate.id}
      onSelect={(candidate) =>
        setPicks({
          ...current,
          draft: selection.toggle(candidate),
        })
      }
    >
      {(candidate) => (
        <>
          <PullRequestActorLabel actor={candidate} tooltip={false} className="min-w-0 flex-1" />
          {selection.selected(candidate) ? (
            <CheckIcon
              aria-label={gt({ context: "person is assigned to the issue" })`Assigned`}
              className="size-3.5 shrink-0"
            />
          ) : null}
        </>
      )}
    </PullRequestCandidatePicker>
  );
}

type TimelineItem =
  | { kind: "comment"; at: number; comment: IssueComment }
  | { kind: "event"; at: number; event: IssueEvent };

function LinkedPullRequestRow({
  link,
  scope,
  onSelect,
  openLink,
}: {
  link: IssueLinkedPullRequest;
  /** The issue's own repository, left off a pull request that lives in it. */
  scope: string;
  onSelect: (() => void) | null;
  openLink: ReturnType<typeof useOpenLink>;
}) {
  const body = (
    <>
      <PullRequestStateGlyph state={link.state} isDraft={link.isDraft} />
      <span className="min-w-0 flex-1 truncate text-sm" dir={textDirection(link.title)}>
        {link.title}
      </span>
      <PullRequestMetaLine className="shrink-0 text-xs text-muted-foreground">
        {link.closesIssue ? (
          <span>
            <T>Closes this issue</T>
          </span>
        ) : null}
        <span className="tabular-nums">
          {link.repository.toLowerCase() === scope.toLowerCase() ? "" : link.repository}#
          {link.number}
        </span>
      </PullRequestMetaLine>
    </>
  );
  const className =
    "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-accent";
  return onSelect ? (
    <button
      type="button"
      className={className}
      onPointerEnter={preloadPullRequestDetailPanel}
      onFocus={preloadPullRequestDetailPanel}
      onClick={onSelect}
    >
      {body}
    </button>
  ) : (
    <a
      href={link.url}
      target="_blank"
      rel="noopener noreferrer"
      className={className}
      onClick={(event) => {
        event.preventDefault();
        void openLink(link.url, { event }).catch(console.error);
      }}
    >
      {body}
    </a>
  );
}

/** The sentence for an event, its source shown as a link where the tracker named one. */
function IssueEventText({
  event,
  sentence,
  onOpen,
  openLink,
}: {
  event: IssueEvent;
  sentence: string;
  /** Opens the source beside this issue, and says whether it did; if not, `openLink` takes it. */
  onOpen: (source: IssueEventReference) => boolean;
  openLink: ReturnType<typeof useOpenLink>;
}) {
  const source = event.reference;
  const at = event.detail === null ? -1 : sentence.indexOf(event.detail);
  if (source === undefined || event.detail === null || at < 0) return <span>{sentence}</span>;
  return (
    <span>
      {sentence.slice(0, at)}
      <InlineButton
        tone="muted"
        render={<a href={source.url} target="_blank" rel="noopener noreferrer" />}
        onPointerEnter={source.kind === "pull-request" ? preloadPullRequestDetailPanel : undefined}
        onFocus={source.kind === "pull-request" ? preloadPullRequestDetailPanel : undefined}
        onClick={(click) => {
          click.preventDefault();
          const modified = click.metaKey || click.ctrlKey || click.shiftKey || click.altKey;
          if (!modified && onOpen(source)) return;
          void openLink(source.url, { event: click }).catch(console.error);
        }}
      >
        {event.detail}
      </InlineButton>
      {sentence.slice(at + event.detail.length)}
    </span>
  );
}

const issueScrollPositions = new LRUCache<number>(128, 64 * 1024);

export function IssueDetailPanel({
  environmentId,
  reference,
  url,
  threadRef = null,
  listEntry = null,
  onSelectPullRequest,
  onSelectIssue,
}: {
  environmentId: EnvironmentId;
  reference: IssueRef;
  /** The link this issue was opened from, kept with any comment fragment for a failed load. */
  url?: string | undefined;
  /** The list row this issue was opened from, shown until the detail arrives. */
  listEntry?: IssueListEntry | null;
  threadRef?: ScopedThreadRef | null;
  /** Opens a linked change request beside this one; absent, the link goes to the host. */
  onSelectPullRequest?: ((reference: PullRequestRef) => void) | undefined;
  /** Opens a referenced issue beside this one; absent, the link goes to the host. */
  onSelectIssue?: ((reference: IssueRef & { readonly url: string }) => void) | undefined;
}) {
  const gt = useGT();
  const messages = useMessages();
  const locale = useFormattingLocale();
  const detailAtom = issueEnvironment.detail({ environmentId, input: reference });
  const detailQuery = useEnvironmentQuery(detailAtom);
  const registry = useContext(RegistryContext);
  const [pager] = useState(() => createIssueCommentPager(detailAtom));
  const { comments, nextCursor, loadingOlder, canLoadOlder } = useAtomValue(pager.view);
  const detail = detailQuery.data;
  const canWrite = useAtomValue(issueEnvironment.comment.permissionAtom(environmentId));
  const projects = useProjects();
  const cwd =
    projects.find((p) => p.environmentId === environmentId && p.id === reference.projectId)
      ?.workspaceRoot ?? "";

  const loadComments = useAtomCommand(issueEnvironment.comments, { reportFailure: false });
  const update = useAtomCommand(issueEnvironment.update, { reportFailure: false });
  const stateOf = useIssueStateOf(environmentId);
  const move = useMoveIssue(environmentId);
  const { copyToClipboard, isCopied } = useCopyToClipboard({ timeout: 1500 });
  const openLink = useOpenLink(threadRef);
  const [editing, setEditing] = useState<{ readonly field: "title" | "body" } | null>(null);
  const [titleDraft, setTitleDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [replyTo, setReplyTo] = useState<{ url: string; comment: IssueComment } | null>(null);
  const composerInputRef = useRef<HTMLTextAreaElement>(null);
  const listPanelRef = useContext(PullRequestMarkdownPanelContext);
  const panelRef = threadRef ?? listPanelRef;
  const scrollKey =
    detail === null
      ? null
      : JSON.stringify([
          panelRef.environmentId,
          panelRef.threadId,
          environmentId,
          reference.projectId,
          detail.url,
        ]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const restoringScroll = useRef(false);
  const editTitleButtonRef = useRef<HTMLButtonElement>(null);
  const titleFormRef = useRef<HTMLFormElement>(null);
  const editDescriptionButtonRef = useRef<HTMLButtonElement>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- restores the issue scroller before paint, including when detail loads after a remount
  useLayoutEffect(() => {
    const scroller = scrollRef.current;
    if (scrollKey === null || scroller === null) return;
    const scrollTop = issueScrollPositions.get(scrollKey) ?? 0;
    if (scrollTop === 0) return;
    restoringScroll.current = true;
    return holdScrollTop(scroller, scrollTop, () => {
      restoringScroll.current = false;
    });
  }, [scrollKey]);

  if (detail === null) {
    const hostUrl = url ?? listEntry?.url;
    if (detailQuery.error !== null && !detailQuery.isPending) {
      return (
        <PullRequestsUnavailableState
          icon={<IssueGlyph.issue />}
          title={gt`Could not load this issue`}
          error={detailQuery.error}
          onRetry={detailQuery.refresh}
          {...(hostUrl
            ? {
                host: {
                  url: hostUrl,
                  threadRef,
                  openLabel: gt`Open on ${{ provider: issueTrackerPresentation(reference.tracker).providerName }}`,
                },
              }
            : {})}
        />
      );
    }
    return <IssueDetailGhost seed={listEntry} openLink={openLink} />;
  }

  // A reply sits under its parent; one whose parent is not loaded stays in the timeline.
  const loadedIds = new Set(comments.map((c) => c.id));
  const repliesByParent = new Map<string, IssueComment[]>();
  const topLevel: IssueComment[] = [];
  for (const c of comments) {
    if (c.parentId === undefined || !loadedIds.has(c.parentId)) {
      topLevel.push(c);
      continue;
    }
    repliesByParent.set(c.parentId, [...(repliesByParent.get(c.parentId) ?? []), c]);
  }
  for (const replies of repliesByParent.values()) {
    replies.sort((a, b) => Date.parse(a.createdAt) - Date.parse(b.createdAt));
  }
  const markdownContext = {
    extensions: { mediaPage: { provider: detail.tracker, url: detail.url } },
    lineBreaks: false,
    threadRef,
    repository: null,
    projectId: reference.projectId,
  };

  const timeline: ReadonlyArray<TimelineItem> = [
    ...topLevel.map((c): TimelineItem => ({
      kind: "comment",
      at: Date.parse(c.createdAt),
      comment: c,
    })),
    ...detail.events.map((e): TimelineItem => ({
      kind: "event",
      at: Date.parse(e.createdAt),
      event: e,
    })),
  ].sort((a, b) => a.at - b.at);

  const access = issueWriteAccess(detail, canWrite, messages);
  const { blocked } = access;
  const canComment = access.comment;
  const canEdit = access.edit;
  const canLabel = access.labels;
  const canAssign = access.assignees;
  const canReact = access.react;
  const shownState = stateOf(detail);
  // A move still in flight shows as the current state, so it is left out of the choices.
  const otherStates =
    access.states.length === 0
      ? []
      : detail.states.filter((state) => state.name !== shownState.name);
  const completionScope: PullRequestCompletionScope | null =
    detail.capabilities.mentions === true
      ? {
          environmentId,
          projectId: reference.projectId,
          support: { mentions: true },
          issue: reference,
        }
      : null;
  const replyTarget =
    replyTo !== null && replyTo.url === detail.url && loadedIds.has(replyTo.comment.id)
      ? replyTo.comment
      : null;
  const startReply = (comment: IssueComment) => {
    flushSync(() => setReplyTo({ url: detail.url, comment }));
    composerInputRef.current?.focus();
  };
  const tracker = issueTrackerPresentation(detail.tracker);
  const currentState = issueStatePresentation(shownState);
  const dayRange = issueDayRange(detail.startDate, detail.dueDate);

  const host = reference.host === undefined ? {} : { host: reference.host };
  const openEventSource = (source: IssueEventReference) => {
    if (source.kind === "pull-request") {
      if (!onSelectPullRequest) return false;
      onSelectPullRequest({
        projectId: reference.projectId,
        ...host,
        repository: source.repository,
        number: source.number,
      });
      return true;
    }
    if (!onSelectIssue) return false;
    onSelectIssue({
      projectId: reference.projectId,
      tracker: reference.tracker,
      ...host,
      scope: source.repository,
      key: String(source.number),
      url: source.url,
    });
    return true;
  };

  const loadOlder = async () => {
    const failure = await pager.loadOlder(registry, (cursor) =>
      loadComments({ environmentId, input: { ...reference, cursor } }),
    );
    if (failure) {
      toastManager.add({ type: "error", title: messages(msg("Older comments could not be read")) });
    }
  };

  const cancelEditing = (target: "title" | "body") => {
    flushSync(() => setEditing(null));
    if (target === "title") {
      editTitleButtonRef.current?.focus({ preventScroll: true });
      return;
    }
    editDescriptionButtonRef.current?.focus({ preventScroll: true });
  };

  const save = async (patch: { title?: string; body?: string }) => {
    const titleForm = titleFormRef.current;
    setSaving(true);
    const result = await update({ environmentId, input: { ...reference, ...patch } });
    setSaving(false);
    if (result._tag === "Failure") {
      toastManager.add({
        type: "error",
        title: messages(msg("The issue could not be updated")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          messages(msg("The tracker refused it.")),
        ),
      });
      return;
    }
    refreshIssueLists(environmentId);
    // A title editor reopened during the save started from the title it replaced.
    const savedTitle = patch.title;
    if (savedTitle !== undefined) {
      setTitleDraft((current) => (current === detail.title ? savedTitle : current));
    }
    // The disabled input drops focus to body while saving; don't steal it if the user moved on.
    const active = document.activeElement;
    const focusHeld = active === document.body || titleForm?.contains(active) === true;
    if (titleForm !== null && titleFormRef.current === titleForm && focusHeld) {
      cancelEditing("title");
    } else {
      // Every opening is a new object, so an editor opened during the save stays open.
      setEditing((current) => (current === editing ? null : current));
    }
  };

  const moveTo = async (state: IssueState) => {
    const result = await move(reference, detail, state);
    if (result?._tag !== "Failure") return;
    toastManager.add({
      type: "error",
      title: messages(msg("The state could not be changed")),
      description: readableFailure(
        squashAtomCommandFailure(result),
        messages(msg("The tracker refused it.")),
      ),
    });
  };

  const currentStateIcon = (
    <currentState.Icon
      aria-hidden
      className={cn("size-3.5 shrink-0", currentState.toneClassName)}
    />
  );
  const stateControl: ReactNode =
    otherStates.length > 0 ? (
      <Menu>
        <MenuTrigger
          render={
            <Button
              size="xs"
              variant="ghost"
              className="-ml-2"
              aria-label={gt`Issue state, ${{ state: currentState.label }}`}
            />
          }
        >
          {currentStateIcon}
          {currentState.label}
          <ChevronDownIcon aria-hidden className="size-3" />
        </MenuTrigger>
        <MenuPopup align="start">
          {otherStates.map((state) => {
            const presentation = issueStatePresentation(state);
            return (
              <MenuItem key={state.name} onClick={() => void moveTo(state)}>
                <presentation.Icon
                  aria-hidden
                  className={cn("size-3.5 shrink-0", presentation.toneClassName)}
                />
                {state.name}
              </MenuItem>
            );
          })}
        </MenuPopup>
      </Menu>
    ) : (
      <span className="flex shrink-0 items-center gap-1">
        {currentStateIcon}
        {currentState.label}
      </span>
    );

  return (
    <div className="relative flex h-full min-h-0 flex-col">
      <div
        ref={scrollRef}
        onScroll={(event) => {
          if (scrollKey !== null && !restoringScroll.current) {
            issueScrollPositions.set(
              scrollKey,
              event.currentTarget.scrollTop,
              8 + scrollKey.length * 2,
            );
          }
        }}
        className={cn(
          "min-h-0 flex-1 overflow-y-auto",
          // Room for the floating composer, so the last comment can scroll clear of it.
          detail.capabilities.comment && "pb-32",
        )}
        data-pull-request-summary-scroll
      >
        <div className="px-4 pb-1">
          <PullRequestDetailTitleRow className="h-7 gap-1 text-sm sm:text-xs">
            {/* Plane keys and the like already start with the project, which would read twice. */}
            {detail.displayKey.toLowerCase().startsWith(detail.scope.toLowerCase()) ? null : (
              <span className="min-w-0 truncate font-medium text-muted-foreground">
                {detail.scope}
              </span>
            )}
            <InlineButton
              className={cn("shrink-0 font-medium", currentState.toneClassName)}
              aria-label={gt`Open ${{ issue: detail.displayKey }} on ${{ provider: tracker.providerName }}`}
              render={<a href={detail.url} target="_blank" rel="noopener noreferrer" />}
              onClick={(event) => {
                event.preventDefault();
                void openLink(detail.url, { event }).catch(console.error);
              }}
            >
              {detail.displayKey}
              <ExternalLinkIcon aria-hidden className="size-2.5" />
            </InlineButton>
            <span className="flex-1" />
            <IssueStartThreadMenu
              environmentId={environmentId}
              reference={{ ...reference, host: reference.host ?? detail.host }}
              issue={detail}
            />
            <IssueThreadLinks
              key={`${environmentId}:${detail.url}`}
              environmentId={environmentId}
              reference={{ ...reference, host: reference.host ?? detail.host }}
              issue={detail}
              threadRef={threadRef}
            />
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={gt`Refresh issue`}
              disabled={detailQuery.isPending}
              onClick={() =>
                void pager.refresh(registry, () => {
                  issueEnvironment.oweDetailRefresh(registry, detailAtom);
                  return executeAtomQuery(registry, detailAtom, {
                    refresh: true,
                    reportFailure: false,
                  });
                })
              }
            >
              <RefreshIcon size="sm" refreshing={detailQuery.isPending} />
            </Button>
          </PullRequestDetailTitleRow>

          {detailQuery.error !== null && !detailQuery.isPending ? (
            <div className="mt-2">
              <Alert variant="error">
                <AlertTitle>{gt`Could not refresh this issue`}</AlertTitle>
                <AlertDescription>{detailQuery.error}</AlertDescription>
              </Alert>
            </div>
          ) : null}

          {editing?.field === "title" ? (
            <form
              ref={titleFormRef}
              className="mt-1 flex items-center gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                const next = titleDraft.trim();
                if (next.length > 0 && next !== detail.title) void save({ title: next });
                else cancelEditing("title");
              }}
            >
              <Input
                autoFocus
                aria-label={gt`Issue title`}
                dir={textDirection(titleDraft) ?? "auto"}
                value={titleDraft}
                disabled={saving}
                onChange={(event) => setTitleDraft(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key !== "Escape") return;
                  event.preventDefault();
                  event.stopPropagation();
                  cancelEditing("title");
                }}
              />
              <Button type="submit" size="sm" disabled={saving}>
                <T>Save</T>
              </Button>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={saving}
                onClick={() => cancelEditing("title")}
              >
                <T>Cancel</T>
              </Button>
            </form>
          ) : (
            <PullRequestDetailTitleRow className="group mt-1 gap-1">
              <h2
                className="min-w-0 flex-1 text-base font-semibold leading-snug"
                dir={textDirection(detail.title)}
              >
                {detail.title}
              </h2>
              {canEdit ? (
                <PullRequestEditButton
                  ref={editTitleButtonRef}
                  aria-label={gt`Edit title`}
                  onClick={() => {
                    setTitleDraft(detail.title);
                    setEditing({ field: "title" });
                  }}
                />
              ) : null}
            </PullRequestDetailTitleRow>
          )}

          <PullRequestMetaLine className="mt-2 min-h-5 text-xs text-muted-foreground">
            <PullRequestActorLabel actor={detail.author} />
            <span>
              <T>
                opened <Var>{<RelativeTime timestamp={detail.createdAt} />}</Var>
              </T>
            </span>
            {detail.closedAt ? (
              <span>
                <T>
                  closed <Var>{<RelativeTime timestamp={detail.closedAt} />}</Var>
                </T>
              </span>
            ) : null}
            {detail.writable ? null : (
              <span>
                <T>Read-only</T>
              </span>
            )}
          </PullRequestMetaLine>

          <WorkflowRunsAbout item={workflowRunsAboutIssue(reference, detail)} />
        </div>

        <PullRequestSection
          key={`description:${detail.url}`}
          openKey={`${scrollKey}:description`}
          title={gt`Description`}
          keepMounted
          actions={
            editing?.field === "body" ? null : (
              <>
                {detail.body.trim().length > 0 ? (
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={gt`Copy description`}
                    onClick={() => copyToClipboard(detail.body, undefined)}
                  >
                    {isCopied ? <CheckIcon /> : <CopyIcon />}
                  </Button>
                ) : null}
                {canEdit ? (
                  <PullRequestEditButton
                    ref={editDescriptionButtonRef}
                    aria-label={gt`Edit description`}
                    onClick={() => setEditing({ field: "body" })}
                  />
                ) : null}
              </>
            )
          }
        >
          <div className="flex flex-col gap-2">
            <PullRequestMarkdownContext value={markdownContext}>
              {editing?.field === "body" ? (
                <PullRequestMarkdownEditor
                  value={detail.body}
                  cwd={cwd}
                  environmentId={environmentId}
                  threadRef={threadRef}
                  label={gt`Description`}
                  completionScope={completionScope}
                  saving={saving}
                  allowEmpty
                  onSave={(next) => void save({ body: next })}
                  onCancel={() => cancelEditing("body")}
                />
              ) : (
                <PullRequestMarkdown
                  text={
                    detail.body.trim().length > 0 ? detail.body : gt`_No description provided._`
                  }
                  cwd={cwd}
                  environmentId={environmentId}
                  threadRef={threadRef}
                />
              )}
            </PullRequestMarkdownContext>
            {detail.reactions !== undefined ? (
              <IssueReactionBar
                reactions={detail.reactions}
                canReact={canReact}
                environmentId={environmentId}
                reference={reference}
              />
            ) : null}
          </div>
        </PullRequestSection>

        <div className="space-y-2 px-4 pb-3">
          <PullRequestMetaRow
            icon={<CircleDotIcon className="size-3.5" />}
            label={gt({ context: "issue status, such as Backlog or Done" })`State`}
          >
            {stateControl}
          </PullRequestMetaRow>
          <PullRequestMetaRow icon={<TagIcon className="size-3.5" />} label={gt`Labels`}>
            <span className="flex min-w-0 flex-wrap items-center gap-1">
              {detail.labels.length === 0 ? (
                <span className="text-muted-foreground">
                  <T context="no labels">None</T>
                </span>
              ) : (
                detail.labels.map((label) => (
                  <PullRequestLabelChip
                    key={label.name}
                    label={label}
                    size="default"
                    className="max-w-48"
                  />
                ))
              )}
              {detail.capabilities.labels ? (
                <IssueLabelPicker
                  environmentId={environmentId}
                  reference={reference}
                  detail={detail}
                  allowed={canLabel}
                  disabledReason={
                    blocked ?? gt`Changing labels needs triage access on this tracker.`
                  }
                />
              ) : null}
            </span>
          </PullRequestMetaRow>
          <PullRequestMetaRow icon={<UsersIcon className="size-3.5" />} label={gt`Assignees`}>
            <span className="flex min-w-0 flex-wrap items-center gap-1.5">
              {detail.assignees.length === 0 ? (
                <span className="text-muted-foreground">
                  <T context="no assignees">None</T>
                </span>
              ) : (
                detail.assignees.map((actor) => (
                  <PullRequestActorLabel key={actor.login} actor={actor} />
                ))
              )}
              {detail.capabilities.assignees ? (
                <IssueAssigneePicker
                  environmentId={environmentId}
                  reference={reference}
                  detail={detail}
                  allowed={canAssign}
                  disabledReason={
                    blocked ?? gt`Changing assignees needs triage access on this tracker.`
                  }
                />
              ) : null}
            </span>
          </PullRequestMetaRow>
          {detail.priority === undefined ? null : (
            <PullRequestMetaRow icon={<FlagIcon className="size-3.5" />} label={gt`Priority`}>
              <IssuePriorityLabel priority={detail.priority} />
            </PullRequestMetaRow>
          )}
          {dayRange === null ? null : (
            <PullRequestMetaRow icon={<CalendarIcon className="size-3.5" />} label={gt`Dates`}>
              <span>{dayRange}</span>
            </PullRequestMetaRow>
          )}
        </div>

        {detail.attachments !== undefined && detail.attachments.length > 0 ? (
          <PullRequestSection
            key={`attachments:${detail.url}`}
            openKey={`${scrollKey}:attachments`}
            title={gt`Attachments (${{ count: detail.attachments.length }})`}
          >
            <ul className="flex flex-col gap-1">
              {detail.attachments.map((attachment) => (
                <li key={attachment.url} className="flex min-w-0 items-center gap-2 text-sm">
                  <PaperclipIcon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                  <InlineButton
                    className="min-w-0 truncate"
                    render={<a href={attachment.url} target="_blank" rel="noopener noreferrer" />}
                    onClick={(event) => {
                      event.preventDefault();
                      void openLink(attachment.url, { event }).catch(console.error);
                    }}
                  >
                    {attachment.name}
                  </InlineButton>
                </li>
              ))}
            </ul>
          </PullRequestSection>
        ) : null}

        {detail.linkedPullRequests.length > 0 ? (
          <PullRequestSection
            key={`linked:${detail.url}`}
            openKey={`${scrollKey}:linked`}
            title={gt`Linked pull requests`}
          >
            <div className="flex flex-col gap-1">
              {detail.linkedPullRequests.map((link) => (
                <LinkedPullRequestRow
                  key={`${link.repository}#${link.number}`}
                  link={link}
                  scope={detail.scope}
                  openLink={openLink}
                  onSelect={
                    // Only a git host's tracker shares its host with the change request it links.
                    onSelectPullRequest && sourceControlClients.find(reference.tracker)
                      ? () =>
                          onSelectPullRequest({
                            projectId: reference.projectId,
                            ...(reference.host === undefined ? {} : { host: reference.host }),
                            repository: link.repository,
                            number: link.number,
                          })
                      : null
                  }
                />
              ))}
            </div>
          </PullRequestSection>
        ) : null}

        <PullRequestSection
          key={`activity:${detail.url}`}
          openKey={`${scrollKey}:activity`}
          title={
            detail.commentCount > 0
              ? gt`Activity (${{ count: formatCount(detail.commentCount, locale) }})`
              : gt`Activity`
          }
        >
          <div className="flex flex-col gap-3">
            {nextCursor !== null ? (
              <Button
                size="sm"
                variant="outline"
                className="self-start"
                disabled={!canLoadOlder}
                onClick={() => void loadOlder()}
              >
                {loadingOlder ? <T>Loading…</T> : <T>Load older comments</T>}
              </Button>
            ) : null}
            {detail.commentsUnavailable ? (
              <p className="text-sm text-muted-foreground">
                <T>Comments could not be loaded.</T>
              </p>
            ) : timeline.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                <T>Nothing has happened here yet.</T>
              </p>
            ) : null}
            {timeline.map((item) =>
              item.kind === "comment" ? (
                <PullRequestMarkdownContext key={`c:${item.comment.id}`} value={markdownContext}>
                  <IssueCommentCard
                    comment={item.comment}
                    replies={repliesByParent.get(item.comment.id)}
                    environmentId={environmentId}
                    reference={reference}
                    cwd={cwd}
                    threadRef={threadRef ?? null}
                    expandedKey={`${scrollKey}:${item.comment.id}`}
                    canWrite={canComment}
                    completionScope={completionScope}
                    canReact={canReact}
                    onReply={
                      canComment &&
                      detail.capabilities.commentReplies === true &&
                      item.comment.parentId === undefined
                        ? startReply
                        : undefined
                    }
                  />
                </PullRequestMarkdownContext>
              ) : (
                <PullRequestMetaLine
                  key={`e:${item.event.id}`}
                  className="px-1 text-xs text-muted-foreground"
                >
                  <PullRequestActorLabel actor={item.event.actor} />
                  <IssueEventText
                    event={item.event}
                    sentence={issueEventSentence(item.event, messages)}
                    onOpen={openEventSource}
                    openLink={openLink}
                  />
                  <span>
                    <RelativeTime timestamp={item.event.createdAt} />
                  </span>
                </PullRequestMetaLine>
              ),
            )}
          </div>
        </PullRequestSection>
      </div>

      {detail.capabilities.comment ? (
        <IssueCommentComposer
          environmentId={environmentId}
          reference={reference}
          issueUrl={detail.url}
          blocked={canComment ? null : (blocked ?? gt`You cannot comment here.`)}
          audiences={detail.commentAudiences === true}
          completionScope={completionScope}
          inputRef={composerInputRef}
          replyTo={replyTarget}
          onCancelReply={() => setReplyTo(null)}
        />
      ) : null}
    </div>
  );
}
