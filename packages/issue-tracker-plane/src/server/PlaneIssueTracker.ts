/**
 * Plane as an issue tracker. A scope is a project identifier (`ENG`) and an issue key its work
 * item identifier (`ENG-123`). Every project has one workflow, so its states are what any work
 * item can move to; a state is closed when Plane groups it as completed or cancelled.
 */
import * as Effect from "effect/Effect";
import {
  type IssueActor,
  type IssueAttachment,
  type IssueCapabilities,
  type IssueComment,
  type IssueEvent,
  type IssueState,
  type IssueViewerPermissions,
  type StandaloneIssueTrackerDescriptor,
} from "@t3tools/contracts";
import type {
  IssueTrackerError,
  StandaloneIssueTrackerApi,
  TrackerIssueSummary,
} from "@t3tools/source-control-core/server/IssueTracker";

import {
  markdownToPlaneHtml,
  planeAssetIds,
  planeHtmlToMarkdown,
  type PlaneMentionable,
} from "./html.ts";
import * as PlaneApi from "./PlaneApi.ts";

const DESCRIPTOR: StandaloneIssueTrackerDescriptor = {
  tracker: PlaneApi.KIND,
  displayName: "Plane",
  host: "plane.so",
  scopeNoun: "project",
  credential: {
    label: "API key",
    helpUrl: "https://docs.plane.so/core-concepts/workspaces/personal-access-token",
    fields: [{ key: "workspace", label: "Workspace slug", placeholder: "my-team" }],
  },
};

const KEY = /^([A-Z0-9][A-Z0-9_]*)-([1-9]\d*)$/u;

/** `https://app.plane.so/<workspace>/browse/<PROJECT>-<n>/`. */
export function parsePlaneIssueUrl(url: URL) {
  if (url.protocol !== "https:" || url.hostname.toLowerCase() !== "app.plane.so") return null;
  const [, workspace, resource, key] = url.pathname.split("/");
  if (workspace === undefined || resource !== "browse" || key === undefined) return null;
  const match = KEY.exec(key.toUpperCase());
  return match?.[1] === undefined
    ? null
    : { host: DESCRIPTOR.host, workspace: workspace.toLowerCase(), scope: match[1], key: match[0] };
}

/** No reactions or pull request panel through Plane's public API. */
const CAPABILITIES: IssueCapabilities = {
  create: true,
  edit: true,
  comment: true,
  commentReplies: true,
  mentions: true,
  labels: true,
  assignees: true,
  reactions: false,
  templates: false,
  linkedPullRequests: false,
  events: true,
  search: true,
};

/** Plane's API does not say what a role allows, so its own refusal explains a denied write. */
const EVERYTHING: IssueViewerPermissions = {
  setState: true,
  comment: true,
  edit: true,
  labels: true,
  assignees: true,
};

const COMMENTS_PAGE = 50;
const GROUP_ORDER: ReadonlyArray<PlaneApi.PlaneStateGroup> = [
  "triage",
  "backlog",
  "unstarted",
  "started",
  "completed",
  "cancelled",
];
const OPEN_GROUPS = GROUP_ORDER.filter((group) => group !== "completed" && group !== "cancelled");
const CLOSED_GROUPS: ReadonlyArray<PlaneApi.PlaneStateGroup> = ["completed", "cancelled"];
/** Signed URLs read at once for a description's images. */
const ASSET_CONCURRENCY = 6;

const isClosedGroup = (group: PlaneApi.PlaneStateGroup) => CLOSED_GROUPS.includes(group);

const hex = (color: string | null | undefined) =>
  color != null && /^#?[0-9a-f]{6}$/iu.test(color.trim()) ? color.trim() : undefined;

function toState(state: PlaneApi.PlaneState): IssueState {
  const color = hex(state.color);
  return {
    category: isClosedGroup(state.group) ? "closed" : "open",
    name: state.name,
    ...(state.group === "completed" ? { closeReason: "completed" } : {}),
    ...(state.group === "cancelled" ? { closeReason: "not planned" } : {}),
    ...(color === undefined ? {} : { color }),
  };
}

/** Workflow order: by group as Plane's board lays them out, then the project's own sequence. */
const workflowOrder = (states: ReadonlyArray<PlaneApi.PlaneState>) =>
  states.toSorted(
    (a, b) =>
      GROUP_ORDER.indexOf(a.group) - GROUP_ORDER.indexOf(b.group) ||
      (a.sequence ?? 0) - (b.sequence ?? 0),
  );

/** Plane serves an avatar under its API origin unless the person linked one elsewhere. */
const avatarUrl = (value: string | null | undefined) =>
  value == null || value.length === 0
    ? null
    : value.startsWith("/")
      ? `${PlaneApi.API_ORIGIN}${value}`
      : value;

function toActor(member: PlaneApi.PlaneMember): IssueActor {
  const name = member.display_name?.trim() || null;
  return {
    login: name ?? member.email?.trim() ?? member.id,
    name,
    avatarUrl: avatarUrl(member.avatar_url),
  };
}

const actorOf = (member: PlaneApi.PlaneMember | null | undefined) =>
  member == null ? null : toActor(member);

const sameText = (a: string | null | undefined, b: string) =>
  a != null && a.trim().toLowerCase() === b.trim().toLowerCase();

const matchesMember = (member: PlaneApi.PlaneMember, named: string) =>
  member.id === named || sameText(member.display_name, named) || sameText(member.email, named);

const issueUrl = (workspace: string, key: string) =>
  `${PlaneApi.APP_ORIGIN}/${encodeURIComponent(workspace)}/browse/${key}/`;

function toSummary(
  item: PlaneApi.PlaneWorkItem,
  workspace: string,
  commentCount = 0,
): TrackerIssueSummary {
  const state = item.state == null ? null : toState(item.state);
  const priority = item.priority == null || item.priority === "none" ? undefined : item.priority;
  return {
    key: item.identifier,
    displayKey: item.identifier,
    title: item.name.trim() || item.identifier,
    url: issueUrl(workspace, item.identifier),
    // The creator arrives only as an id, and naming them would cost a read per row.
    author: null,
    state: state ?? { category: "open", name: "Unknown" },
    createdAt: item.created_at,
    updatedAt: item.updated_at,
    closedAt: state?.category === "closed" ? (item.completed_at ?? null) : null,
    assignees: (item.assignees ?? []).map(toActor),
    labels: (item.labels ?? []).map((label) => ({
      name: label.name,
      color: hex(label.color) ?? null,
    })),
    commentCount,
    ...(priority === undefined ? {} : { priority }),
    ...(item.start_date == null ? {} : { startDate: item.start_date }),
    ...(item.target_date == null ? {} : { dueDate: item.target_date }),
  };
}

/** Members by the display name a mention shows; one without a display name cannot be mentioned. */
const mentionable = (members: ReadonlyArray<PlaneApi.PlaneMember>): PlaneMentionable[] =>
  members.flatMap((member) => {
    const handle = member.display_name?.trim();
    return handle ? [{ id: member.id, handle }] : [];
  });

interface CommentContext {
  readonly url: string;
  readonly signedUrls: ReadonlyMap<string, string>;
  readonly people: ReadonlyArray<PlaneMentionable>;
  readonly viewerId: string | null;
}

/** A moderator's hidden comment still comes back with its body, so it is left out. */
function toComments(
  comments: ReadonlyArray<PlaneApi.PlaneComment>,
  context: CommentContext,
): IssueComment[] {
  return comments.flatMap((comment): IssueComment[] => {
    if (comment.hidden_at != null) return [];
    const authorId = comment.actor?.id ?? null;
    return [
      {
        id: comment.id,
        author: actorOf(comment.actor),
        body: planeHtmlToMarkdown(comment.comment_html ?? "", context.signedUrls, context.people),
        createdAt: comment.created_at,
        url: context.url,
        ...(comment.parent_id == null ? {} : { parentId: comment.parent_id }),
        ...(comment.edited_at == null ? {} : { editedAt: comment.edited_at }),
        viewerCanEdit: authorId !== null && authorId === context.viewerId,
      },
    ];
  });
}

/** Plane records each change as its own activity, naming states, labels and people. */
function toEvents(
  activities: ReadonlyArray<PlaneApi.PlaneActivity>,
  states: ReadonlyArray<PlaneApi.PlaneState>,
): IssueEvent[] {
  const groupOf = new Map(states.map((state) => [state.name, state.group]));
  const closed = (name: string | null | undefined) => {
    const group = name == null ? undefined : groupOf.get(name);
    return group !== undefined && isClosedGroup(group);
  };
  return activities.flatMap((activity): IssueEvent[] => {
    const before = activity.old_value?.trim() || null;
    const after = activity.new_value?.trim() || null;
    const event = (kind: IssueEvent["kind"], detail: string | null): IssueEvent[] => [
      {
        id: activity.id,
        kind,
        actor: actorOf(activity.actor),
        createdAt: activity.created_at,
        detail,
      },
    ];
    switch (activity.field) {
      case "state":
        if (closed(after) && !closed(before)) return event("closed", after);
        if (closed(before) && !closed(after)) return event("reopened", after);
        return event("state-changed", after);
      case "labels":
        return after !== null
          ? event("labeled", after)
          : before !== null
            ? event("unlabeled", before)
            : [];
      case "assignees":
        return after !== null
          ? event("assigned", after)
          : before !== null
            ? event("unassigned", before)
            : [];
      case "name":
        return after === null ? [] : event("renamed", after);
      default:
        return [];
    }
  });
}

export const make: Effect.Effect<StandaloneIssueTrackerApi, never, PlaneApi.PlaneApi> = Effect.gen(
  function* () {
    const plane = yield* PlaneApi.PlaneApi;

    const projectKey = (scope: string) => scope.trim().toUpperCase();

    const requireKey = (operation: string, key: string) => {
      const trimmed = key.trim().toUpperCase();
      return KEY.test(trimmed)
        ? Effect.succeed(trimmed)
        : Effect.fail(
            PlaneApi.fail(
              operation,
              "not-found",
              "Plane has no work item by that key, or this account cannot see it.",
            ),
          );
    };

    /** The work item a write names, refused unless it is one of the bound project's. */
    const requireProjectItem = Effect.fn("PlaneIssueTracker.requireProjectItem")(function* (
      operation: string,
      input: { readonly scope: string; readonly key: string },
    ) {
      const key = yield* requireKey(operation, input.key);
      const project = projectKey(input.scope);
      if (!key.startsWith(`${project}-`)) {
        return yield* PlaneApi.fail(
          operation,
          "failed",
          `${key} does not belong to Plane project ${project}.`,
        );
      }
      const item = yield* plane.getWorkItem(key);
      return { project, item };
    });

    /** Signed URLs for the assets named; one that cannot be signed is left out. */
    const signAssets = (ids: ReadonlyArray<string>) =>
      Effect.forEach(
        ids,
        (id) =>
          plane.assetUrl(id).pipe(
            Effect.map((url) => [[id, url] as const]),
            Effect.orElseSucceed(() => []),
          ),
        { concurrency: ASSET_CONCURRENCY },
      ).pipe(Effect.map((pairs) => new Map(pairs.flat())));

    /** Without the member list a write keeps `@name` as text rather than failing. */
    const mentionablePeople = (project: string) =>
      plane.members(project).pipe(
        Effect.map(({ members }) => mentionable(members)),
        Effect.orElseSucceed((): PlaneMentionable[] => []),
      );

    /**
     * Logins are display names, which members can share. A name already on the work item keeps
     * the person it shows; any other name must match exactly one member.
     */
    const memberIds = Effect.fn("PlaneIssueTracker.memberIds")(function* (
      operation: string,
      project: string,
      named: ReadonlyArray<string>,
      held: ReadonlyArray<PlaneApi.PlaneMember> = [],
    ): Effect.fn.Return<string[], IssueTrackerError> {
      if (named.length === 0) return [];
      const { members } = yield* plane.members(project);
      return yield* Effect.forEach(named, (name) => {
        const kept = held.find((member) => toActor(member).login === name);
        if (kept !== undefined) return Effect.succeed(kept.id);
        const found = members.filter((member) => matchesMember(member, name));
        if (found.length === 1) return Effect.succeed(found[0]!.id);
        return Effect.fail(
          PlaneApi.fail(
            operation,
            "failed",
            found.length === 0
              ? `"${name}" is not a member of Plane project ${project}.`
              : `More than one member of Plane project ${project} is named "${name}". Name them by email instead.`,
          ),
        );
      });
    });

    const labelIds = Effect.fn("PlaneIssueTracker.labelIds")(function* (
      operation: string,
      project: string,
      named: ReadonlyArray<string>,
    ): Effect.fn.Return<string[], IssueTrackerError> {
      if (named.length === 0) return [];
      const { labels } = yield* plane.labels(project);
      return yield* Effect.forEach(named, (name) => {
        const found = labels.find((label) => sameText(label.name, name));
        return found === undefined
          ? Effect.fail(
              PlaneApi.fail(
                operation,
                "failed",
                `Plane project ${project} has no label "${name}".`,
              ),
            )
          : Effect.succeed(found.id);
      });
    });

    const api: StandaloneIssueTrackerApi = {
      kind: PlaneApi.KIND,
      capabilities: CAPABILITIES,
      standalone: DESCRIPTOR,
      parseIssueUrl: parsePlaneIssueUrl,

      probeCredential: (credential) =>
        Effect.all([plane.me(credential), plane.projects(credential)], { concurrency: 2 }).pipe(
          Effect.map(([me, projects]) => ({
            account: me.display_name?.trim() || me.email?.trim() || me.id,
            workspace: PlaneApi.workspaceSlug(credential.fields["workspace"] ?? "") ?? undefined,
            scopes: projects.flatMap((project) =>
              project.identifier.trim() && project.name.trim()
                ? [{ key: project.identifier, name: project.name }]
                : [],
            ),
          })),
        ),

      getViewer: () => plane.me().pipe(Effect.map((me) => toActor(me).login)),

      listIssues: Effect.fn("PlaneIssueTracker.listIssues")(function* (input) {
        if (input.involvement === "mentioned") {
          return yield* PlaneApi.fail(
            "listIssues",
            "failed",
            "Plane cannot list work items by who was mentioned.",
          );
        }
        const project = projectKey(input.scope);
        const workspace = yield* plane.workspace;
        const needsMe = input.involvement !== "all";
        const [me, assigneeIds, labelFilter] = yield* Effect.all(
          [
            needsMe ? plane.me() : Effect.succeed(null),
            input.assignee === undefined
              ? Effect.succeed([])
              : memberIds("listIssues", project, [input.assignee]),
            input.labels === undefined || input.labels.length === 0
              ? Effect.succeed([])
              : labelIds("listIssues", project, input.labels),
          ],
          { concurrency: 3 },
        );
        // Plane filters by one assignee server-side; the rest are filtered here.
        const assigneeId = input.involvement === "assigned" ? me?.id : assigneeIds[0];
        const page = yield* plane.listWorkItems({
          project,
          stateGroups:
            input.state === "all" ? null : input.state === "open" ? OPEN_GROUPS : CLOSED_GROUPS,
          assigneeId,
          search: input.query,
          orderBy: input.sort === "created" ? "-created_at" : "-updated_at",
          limit: input.limit,
          cursor: input.cursor,
        });
        const kept = page.items.filter(
          (item) =>
            (input.involvement !== "authored" || item.created_by_id === me?.id) &&
            (assigneeIds[0] === undefined ||
              (item.assignees ?? []).some((member) => member.id === assigneeIds[0])) &&
            labelFilter.every((id) => (item.labels ?? []).some((label) => label.id === id)),
        );
        return {
          items: kept.map((item) => toSummary(item, workspace)),
          nextCursor: page.nextCursor,
        };
      }),

      getIssue: Effect.fn("PlaneIssueTracker.getIssue")(function* (input) {
        const key = yield* requireKey("getIssue", input.key);
        const project = key.slice(0, key.lastIndexOf("-"));
        const [workspace, item] = yield* Effect.all([plane.workspace, plane.getWorkItem(key)], {
          concurrency: 2,
        });
        const [states, page, activities, attachments, me, people_] = yield* Effect.all(
          [
            plane.states(project),
            plane.comments({ project, id: item.id, limit: COMMENTS_PAGE }),
            plane.activities(project, item.id).pipe(Effect.orElseSucceed(() => [])),
            plane.attachments(project, item.id).pipe(Effect.orElseSucceed(() => [])),
            plane.me().pipe(Effect.orElseSucceed(() => null)),
            plane.members(project).pipe(Effect.orElseSucceed(() => ({ members: [] }))),
          ],
          { concurrency: 6 },
        );
        const html = item.description_html ?? "";
        const signedUrls = yield* signAssets([
          ...planeAssetIds(html),
          ...page.items.flatMap((comment) => planeAssetIds(comment.comment_html ?? "")),
          ...attachments.map((attachment) => attachment.id),
        ]);
        const people = mentionable(people_.members);
        const comments = toComments(page.items, {
          url: issueUrl(workspace, key),
          signedUrls,
          people,
          viewerId: me?.id ?? null,
        });
        const summary = toSummary(item, workspace, comments.length);
        const files = attachments.flatMap((attachment): IssueAttachment[] => {
          const url = signedUrls.get(attachment.id);
          return url === undefined
            ? []
            : [
                {
                  name: attachment.name?.trim() || "attachment",
                  url,
                  contentType: attachment.content_type?.trim() || null,
                  size: attachment.size ?? null,
                },
              ];
        });
        return {
          ...summary,
          author: actorOf(people_.members.find((member) => member.id === item.created_by_id)),
          body: planeHtmlToMarkdown(html, signedUrls, people),
          viewer: me === null ? null : toActor(me).login,
          viewerPermissions: EVERYTHING,
          states: workflowOrder(states).map(toState),
          comments,
          commentsCursor: page.nextCursor,
          events: toEvents(activities, states),
          linkedPullRequests: [],
          attachments: files,
        };
      }),

      getComments: Effect.fn("PlaneIssueTracker.getComments")(function* (input) {
        const key = yield* requireKey("getComments", input.key);
        const project = key.slice(0, key.lastIndexOf("-"));
        const [workspace, item, me, members] = yield* Effect.all(
          [
            plane.workspace,
            plane.getWorkItem(key),
            plane.me().pipe(Effect.orElseSucceed(() => null)),
            plane.members(project).pipe(Effect.orElseSucceed(() => ({ members: [] }))),
          ],
          { concurrency: 4 },
        );
        const page = yield* plane.comments({
          project,
          id: item.id,
          cursor: input.cursor,
          limit: COMMENTS_PAGE,
        });
        const signedUrls = yield* signAssets(
          page.items.flatMap((comment) => planeAssetIds(comment.comment_html ?? "")),
        );
        return {
          comments: toComments(page.items, {
            url: issueUrl(workspace, key),
            signedUrls,
            people: mentionable(members.members),
            viewerId: me?.id ?? null,
          }),
          nextCursor: page.nextCursor,
        };
      }),

      create: Effect.fn("PlaneIssueTracker.create")(function* (input) {
        const project = projectKey(input.scope);
        const [workspace, labels, assignees, people] = yield* Effect.all([
          plane.workspace,
          labelIds("create", project, input.labels),
          memberIds("create", project, input.assignees),
          mentionablePeople(project),
        ]);
        const created = yield* plane.createWorkItem(project, {
          name: input.title,
          description_html: markdownToPlaneHtml(input.body, people),
          ...(labels.length === 0 ? {} : { label_ids: labels }),
          ...(assignees.length === 0 ? {} : { assignee_ids: assignees }),
        });
        const key = `${project}-${created.sequence_id}`;
        return { key, displayKey: key, url: issueUrl(workspace, key) };
      }),

      comment: Effect.fn("PlaneIssueTracker.comment")(function* (input) {
        const { project, item } = yield* requireProjectItem("comment", input);
        const people = yield* mentionablePeople(project);
        yield* plane.addComment(project, item.id, {
          html: markdownToPlaneHtml(input.body, people),
          parentId: input.parentId,
        });
      }),

      updateComment: Effect.fn("PlaneIssueTracker.updateComment")(function* (input) {
        const { project, item } = yield* requireProjectItem("updateComment", input);
        const people = yield* mentionablePeople(project);
        yield* plane.updateComment(
          project,
          item.id,
          input.commentId,
          markdownToPlaneHtml(input.body, people),
        );
      }),

      deleteComment: Effect.fn("PlaneIssueTracker.deleteComment")(function* (input) {
        const { project, item } = yield* requireProjectItem("deleteComment", input);
        yield* plane.deleteComment(project, item.id, input.commentId);
      }),

      update: Effect.fn("PlaneIssueTracker.update")(function* (input) {
        const { project, item } = yield* requireProjectItem("update", input);
        const [labels, assignees, people] = yield* Effect.all([
          input.labels === undefined ? Effect.undefined : labelIds("update", project, input.labels),
          input.assignees === undefined
            ? Effect.undefined
            : memberIds("update", project, input.assignees, item.assignees ?? []),
          input.body === undefined ? Effect.succeed([]) : mentionablePeople(project),
        ]);
        yield* plane.updateWorkItem(project, item.id, {
          ...(input.title === undefined ? {} : { name: input.title }),
          ...(input.body === undefined
            ? {}
            : { description_html: markdownToPlaneHtml(input.body, people) }),
          ...(labels === undefined ? {} : { label_ids: labels }),
          ...(assignees === undefined ? {} : { assignee_ids: assignees }),
        });
      }),

      setState: Effect.fn("PlaneIssueTracker.setState")(function* (input) {
        const { project, item } = yield* requireProjectItem("setState", input);
        if (item.state?.name === input.state) return;
        const states = yield* plane.states(project);
        const wanted = states.find((state) => state.name === input.state);
        if (wanted === undefined) {
          return yield* PlaneApi.fail(
            "setState",
            "failed",
            `Plane project ${project} has no state "${input.state}".`,
          );
        }
        yield* plane.updateWorkItem(project, item.id, { state_id: wanted.id });
      }),

      listCandidates: (input) => {
        const project = projectKey(input.scope);
        return Effect.all([plane.labels(project), plane.members(project), plane.states(project)], {
          concurrency: 3,
        }).pipe(
          Effect.map(([labels, people, states]) => ({
            labels: labels.labels.map((label) => ({
              name: label.name,
              color: hex(label.color) ?? null,
              description: label.description?.trim() || null,
            })),
            assignees: people.members.map((member) => ({ ...toActor(member), id: member.id })),
            truncated: labels.truncated || people.truncated,
            states: workflowOrder(states).map(toState),
          })),
        );
      },
    };
    return api;
  },
);
