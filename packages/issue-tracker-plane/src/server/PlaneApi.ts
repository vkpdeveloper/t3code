/**
 * Plane Cloud's REST API (v2), signed with the API key saved in Settings and scoped to the
 * workspace slug saved beside it. Project paths take the project identifier (`ENG`), so nothing
 * here needs Plane's project ids.
 */
import * as Cause from "effect/Cause";
import * as Clock from "effect/Clock";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as Schema from "effect/Schema";
import * as HttpClient from "effect/http/HttpClient";
import * as HttpClientRequest from "effect/http/HttpClientRequest";
import * as HttpClientResponse from "effect/http/HttpClientResponse";
import { IssueTrackerKind } from "@t3tools/contracts/issue";
import {
  IssueTrackerError,
  type IssueTrackerCredential,
} from "@t3tools/source-control-core/server/IssueTracker";
import * as IssueTrackerHost from "@t3tools/source-control-core/server/IssueTrackerHost";

export const KIND = IssueTrackerKind.make("plane");
export const API_ORIGIN = "https://api.plane.so";
export const APP_ORIGIN = "https://app.plane.so";
const REQUEST_TIMEOUT = "30 seconds";
const PAGE = 100;
/** Lists are read to the end up to this many pages; a longer one is reported truncated. */
const MAX_PAGES = 10;

const Nullable = <S extends Schema.Top>(schema: S) => Schema.optional(Schema.NullOr(schema));

const Member = Schema.Struct({
  id: Schema.String,
  display_name: Nullable(Schema.String),
  avatar_url: Nullable(Schema.String),
  email: Nullable(Schema.String),
});
export type PlaneMember = typeof Member.Type;

export const StateGroup = Schema.Literals([
  "backlog",
  "unstarted",
  "started",
  "completed",
  "cancelled",
  "triage",
]);
export type PlaneStateGroup = typeof StateGroup.Type;

const State = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  color: Nullable(Schema.String),
  group: StateGroup,
  sequence: Nullable(Schema.Number),
});
export type PlaneState = typeof State.Type;

const Label = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  color: Nullable(Schema.String),
  description: Nullable(Schema.String),
});
export type PlaneLabel = typeof Label.Type;

export const Priority = Schema.Literals(["urgent", "high", "medium", "low", "none"]);
export type PlanePriority = typeof Priority.Type;

const WorkItem = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  identifier: Schema.String,
  project_id: Schema.String,
  description_html: Nullable(Schema.String),
  priority: Nullable(Priority),
  state: Nullable(State),
  assignees: Nullable(Schema.Array(Member)),
  labels: Nullable(Schema.Array(Label)),
  start_date: Nullable(Schema.String),
  target_date: Nullable(Schema.String),
  completed_at: Nullable(Schema.String),
  created_at: Schema.String,
  updated_at: Schema.String,
  created_by_id: Nullable(Schema.String),
});
export type PlaneWorkItem = typeof WorkItem.Type;

const Comment = Schema.Struct({
  id: Schema.String,
  comment_html: Nullable(Schema.String),
  actor: Nullable(Member),
  created_at: Schema.String,
  parent_id: Nullable(Schema.String),
  edited_at: Nullable(Schema.String),
  /** Set when a moderator hid the comment; the API still returns its body. */
  hidden_at: Nullable(Schema.String),
});
export type PlaneComment = typeof Comment.Type;

const Activity = Schema.Struct({
  id: Schema.String,
  verb: Schema.String,
  field: Nullable(Schema.String),
  old_value: Nullable(Schema.String),
  new_value: Nullable(Schema.String),
  actor: Nullable(Member),
  created_at: Schema.String,
});
export type PlaneActivity = typeof Activity.Type;

const Attachment = Schema.Struct({
  id: Schema.String,
  name: Nullable(Schema.String),
  content_type: Nullable(Schema.String),
  size: Nullable(Schema.Number),
});
export type PlaneAttachment = typeof Attachment.Type;

const Project = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  identifier: Schema.String,
});

const Me = Schema.Struct({
  id: Schema.String,
  display_name: Nullable(Schema.String),
  email: Nullable(Schema.String),
});
export type PlaneMe = typeof Me.Type;

/** `next` is the offset of the following page, null on the last. */
const OffsetPage = <S extends Schema.Top>(item: S) =>
  Schema.Struct({ data: Schema.Array(item), next: Nullable(Schema.Number) });

const CursorPage = <S extends Schema.Top>(item: S) =>
  Schema.Struct({
    data: Schema.Array(item),
    next_cursor: Nullable(Schema.String),
    has_more: Nullable(Schema.Boolean),
  });

export interface CursorSlice<A> {
  readonly items: ReadonlyArray<A>;
  readonly nextCursor: string | null;
}

const toSlice = <A>(page: {
  readonly data: ReadonlyArray<A>;
  readonly next_cursor?: string | null | undefined;
  readonly has_more?: boolean | null | undefined;
}): CursorSlice<A> => ({
  items: page.data,
  nextCursor: page.has_more === true ? (page.next_cursor ?? null) : null,
});

const ErrorBody = Schema.fromJsonString(
  Schema.Struct({
    detail: Nullable(Schema.String),
    errors: Nullable(Schema.Array(Schema.Struct({ message: Nullable(Schema.String) }))),
  }),
);
const decodeErrorBody = Schema.decodeUnknownOption(ErrorBody);

export const fail = (
  operation: string,
  reason: IssueTrackerError["reason"],
  detail: string,
  extra: { readonly retryAt?: number | undefined; readonly cause?: unknown } = {},
) =>
  new IssueTrackerError({
    tracker: KIND,
    operation,
    reason,
    detail,
    ...(extra.retryAt === undefined ? {} : { retryAt: extra.retryAt }),
    ...(extra.cause === undefined ? {} : { cause: extra.cause }),
  });

/** The slug in `app.plane.so/<slug>/...`, from the slug itself or any workspace URL. */
export function workspaceSlug(value: string): string | null {
  const trimmed = value.trim();
  const url = URL.parse(trimmed);
  const slug = url === null ? trimmed : (url.pathname.split("/").find((part) => part) ?? "");
  return /^[a-z0-9][a-z0-9_-]*$/iu.test(slug) ? slug.toLowerCase() : null;
}

interface PlaneWorkspace {
  readonly slug: string;
  readonly key: string;
}

const toWorkspace = (operation: string, credential: IssueTrackerCredential) => {
  const slug = workspaceSlug(credential.fields["workspace"] ?? "");
  return slug === null
    ? Effect.fail(
        fail(operation, "unauthenticated", "Enter the Plane workspace slug from its URL."),
      )
    : Effect.succeed<PlaneWorkspace>({ slug, key: credential.token });
};

function retryAt(value: string | undefined, now: number): number | undefined {
  const seconds = /^\d+$/u.test(value?.trim() ?? "") ? Number(value) : Number.NaN;
  return Number.isSafeInteger(seconds) ? now + seconds * 1_000 : undefined;
}

type Query = Readonly<Record<string, string | number | undefined>>;

const project = (identifier: string) => `/projects/${encodeURIComponent(identifier)}`;
const item = (identifier: string, id: string) =>
  `${project(identifier)}/work-items/${encodeURIComponent(id)}`;

export interface ListWorkItemsInput {
  readonly project: string;
  readonly stateGroups: ReadonlyArray<PlaneStateGroup> | null;
  readonly assigneeId?: string | undefined;
  readonly search?: string | undefined;
  readonly orderBy: "-updated_at" | "-created_at";
  readonly limit: number;
  readonly cursor?: string | undefined;
}

export class PlaneApi extends Context.Service<
  PlaneApi,
  {
    /** The workspace slug issue URLs name. Fails when Plane is not connected. */
    readonly workspace: Effect.Effect<string, IssueTrackerError>;
    /** Takes the credential so it can vet a new one before it is stored. */
    readonly me: (credential?: IssueTrackerCredential) => Effect.Effect<PlaneMe, IssueTrackerError>;
    readonly projects: (
      credential?: IssueTrackerCredential,
    ) => Effect.Effect<ReadonlyArray<typeof Project.Type>, IssueTrackerError>;
    readonly states: (
      project: string,
    ) => Effect.Effect<ReadonlyArray<PlaneState>, IssueTrackerError>;
    readonly labels: (
      project: string,
    ) => Effect.Effect<
      { readonly labels: ReadonlyArray<PlaneLabel>; readonly truncated: boolean },
      IssueTrackerError
    >;
    readonly members: (
      project: string,
    ) => Effect.Effect<
      { readonly members: ReadonlyArray<PlaneMember>; readonly truncated: boolean },
      IssueTrackerError
    >;
    readonly listWorkItems: (
      input: ListWorkItemsInput,
    ) => Effect.Effect<CursorSlice<PlaneWorkItem>, IssueTrackerError>;
    /** By `ENG-12`, with its description, state, people and labels. */
    readonly getWorkItem: (key: string) => Effect.Effect<PlaneWorkItem, IssueTrackerError>;
    /** Newest first. */
    readonly comments: (input: {
      readonly project: string;
      readonly id: string;
      readonly cursor?: string | undefined;
      readonly limit: number;
    }) => Effect.Effect<CursorSlice<PlaneComment>, IssueTrackerError>;
    readonly activities: (
      project: string,
      id: string,
    ) => Effect.Effect<ReadonlyArray<PlaneActivity>, IssueTrackerError>;
    readonly attachments: (
      project: string,
      id: string,
    ) => Effect.Effect<ReadonlyArray<PlaneAttachment>, IssueTrackerError>;
    /** A short-lived URL that serves an uploaded asset without the API key. */
    readonly assetUrl: (assetId: string) => Effect.Effect<string, IssueTrackerError>;
    readonly createWorkItem: (
      project: string,
      body: Record<string, unknown>,
    ) => Effect.Effect<{ readonly sequence_id: number }, IssueTrackerError>;
    readonly updateWorkItem: (
      project: string,
      id: string,
      body: Record<string, unknown>,
    ) => Effect.Effect<void, IssueTrackerError>;
    readonly addComment: (
      project: string,
      id: string,
      comment: { readonly html: string; readonly parentId?: string | undefined },
    ) => Effect.Effect<void, IssueTrackerError>;
    /** Plane answers 404 for a comment on another work item, which proves ownership. */
    readonly updateComment: (
      project: string,
      id: string,
      commentId: string,
      html: string,
    ) => Effect.Effect<void, IssueTrackerError>;
    readonly deleteComment: (
      project: string,
      id: string,
      commentId: string,
    ) => Effect.Effect<void, IssueTrackerError>;
  }
>()("@t3tools/issue-tracker-plane/server/PlaneApi") {}

export const make = Effect.gen(function* () {
  const httpClient = yield* HttpClient.HttpClient;
  const host = yield* IssueTrackerHost.IssueTrackerHost;

  const storedWorkspace = (operation: string) =>
    host.credentials.get(KIND).pipe(
      Effect.flatMap(
        Effect.fromOption(() =>
          fail(operation, "unauthenticated", "Plane is not connected on this server."),
        ),
      ),
      Effect.flatMap((credential) => toWorkspace(operation, credential)),
    );

  const refusal = Effect.fn("PlaneApi.refusal")(function* (
    operation: string,
    response: HttpClientResponse.HttpClientResponse,
  ): Effect.fn.Return<never, IssueTrackerError> {
    const now = yield* Clock.currentTimeMillis;
    const body = yield* response.text.pipe(Effect.orElseSucceed(() => ""));
    const said = Option.match(decodeErrorBody(body), {
      onNone: () => undefined,
      onSome: (error) =>
        [...(error.errors ?? []).map((entry) => entry.message), error.detail]
          .find((message) => message != null && message.trim().length > 0)
          ?.trim(),
    });
    if (response.status === 429) {
      return yield* fail(operation, "rate-limited", "Plane's rate limit was reached.", {
        retryAt: retryAt(response.headers["retry-after"], now),
      });
    }
    if (response.status === 401) {
      return yield* fail(operation, "unauthenticated", "Plane rejected the API key.");
    }
    if (response.status === 404) {
      return yield* fail(
        operation,
        "not-found",
        "Plane has nothing at that address. Check the workspace slug and project.",
      );
    }
    // Plane's own message can echo request content, so it stays in the cause.
    return yield* fail(
      operation,
      "failed",
      response.status === 403
        ? "This Plane account is not allowed to do that."
        : `Plane returned HTTP ${response.status}.`,
      { cause: said ?? body.slice(0, 500) },
    );
  });

  const send = Effect.fn("PlaneApi.send")(function* <S extends Schema.Top>(
    operation: string,
    schema: S,
    request: {
      readonly method: "GET" | "POST" | "PATCH" | "DELETE";
      /** Under `/api/<version>/workspaces/<slug>`, unless `absolute`. */
      readonly path: string;
      readonly absolute?: boolean;
      readonly version?: "v1" | "v2";
      readonly query?: Query;
      readonly body?: unknown;
      readonly credential?: IssueTrackerCredential | undefined;
    },
  ): Effect.fn.Return<S["Type"], IssueTrackerError, S["DecodingServices"]> {
    yield* Effect.annotateCurrentSpan({ "plane.operation": operation });
    const workspace =
      request.credential === undefined
        ? yield* storedWorkspace(operation)
        : yield* toWorkspace(operation, request.credential);
    const prefix = request.absolute
      ? `/api/${request.version ?? "v2"}`
      : `/api/${request.version ?? "v2"}/workspaces/${encodeURIComponent(workspace.slug)}`;
    const base = HttpClientRequest.make(request.method)(`${API_ORIGIN}${prefix}${request.path}`, {
      urlParams: Object.entries(request.query ?? {}).flatMap(([key, value]) =>
        value === undefined ? [] : [[key, String(value)] as const],
      ),
    }).pipe(HttpClientRequest.acceptJson, HttpClientRequest.setHeader("X-Api-Key", workspace.key));
    const unreachable = (cause: unknown) =>
      fail(operation, "failed", "Plane could not be reached.", { cause });
    // The deadline covers the body too: a server can send its headers and then stall.
    return yield* Effect.gen(function* () {
      const response = yield* httpClient
        .execute(
          request.body === undefined
            ? base
            : base.pipe(HttpClientRequest.bodyJsonUnsafe(request.body)),
        )
        .pipe(Effect.mapError(unreachable));
      if (response.status < 200 || response.status >= 300) {
        return yield* refusal(operation, response);
      }
      if (response.status === 204) return undefined as S["Type"];
      return yield* HttpClientResponse.schemaBodyJson(schema)(response).pipe(
        Effect.mapError((cause) =>
          fail(operation, "failed", "Plane returned an unexpected body.", { cause }),
        ),
      );
    }).pipe(
      Effect.timeout(REQUEST_TIMEOUT),
      Effect.mapError((error) => (Cause.isTimeoutError(error) ? unreachable(error) : error)),
    );
  });

  const me: PlaneApi["Service"]["me"] = (credential) =>
    send("me", Me, { method: "GET", path: "/users/me/", absolute: true, credential });

  const everyPage = Effect.fn("PlaneApi.everyPage")(function* <S extends Schema.Top>(
    operation: string,
    item: S,
    request: {
      readonly path: string;
      readonly query?: Query;
      readonly credential?: IssueTrackerCredential | undefined;
    },
  ): Effect.fn.Return<
    { readonly items: ReadonlyArray<S["Type"]>; readonly truncated: boolean },
    IssueTrackerError,
    S["DecodingServices"]
  > {
    const items: S["Type"][] = [];
    let offset = 0;
    for (let read = 0; read < MAX_PAGES; read++) {
      const page = yield* send(operation, OffsetPage(item), {
        method: "GET",
        path: request.path,
        query: { ...request.query, per_page: PAGE, offset },
        credential: request.credential,
      });
      items.push(...page.data);
      if (page.next == null || page.data.length === 0) return { items, truncated: false };
      offset = page.next;
    }
    return { items, truncated: true };
  });

  const projects: PlaneApi["Service"]["projects"] = (credential) =>
    everyPage("projects", Project, {
      path: "/projects/",
      query: { fields: "id,name,identifier" },
      credential,
    }).pipe(Effect.map((page) => page.items));

  const states: PlaneApi["Service"]["states"] = (identifier) =>
    send("states", OffsetPage(State), {
      method: "GET",
      path: `${project(identifier)}/states/`,
      query: { per_page: PAGE },
    }).pipe(Effect.map((page) => page.data));

  const labels: PlaneApi["Service"]["labels"] = (identifier) =>
    everyPage("labels", Label, { path: `${project(identifier)}/labels/` }).pipe(
      Effect.map((page) => ({ labels: page.items, truncated: page.truncated })),
    );

  const members: PlaneApi["Service"]["members"] = (identifier) =>
    everyPage("members", Schema.Struct({ member: Nullable(Member) }), {
      path: `${project(identifier)}/members/`,
      query: { expand: "member" },
    }).pipe(
      Effect.map((page) => ({
        members: page.items.flatMap((row) => (row.member == null ? [] : [row.member])),
        truncated: page.truncated,
      })),
    );

  const listWorkItems: PlaneApi["Service"]["listWorkItems"] = (input) =>
    send("listWorkItems", CursorPage(WorkItem), {
      method: "GET",
      path: `${project(input.project)}/work-items/`,
      query: {
        paginate: "cursor",
        per_page: input.limit,
        cursor: input.cursor,
        order_by: input.orderBy,
        expand: "state,assignees,labels",
        state_group__in: input.stateGroups?.join(","),
        assignee_id: input.assigneeId,
        search: input.search,
      },
    }).pipe(Effect.map(toSlice));

  const getWorkItem: PlaneApi["Service"]["getWorkItem"] = (key) =>
    send("getWorkItem", WorkItem, {
      method: "GET",
      path: `/work-items/${encodeURIComponent(key)}/`,
      query: { expand: "state,assignees,labels" },
    });

  const comments: PlaneApi["Service"]["comments"] = (input) =>
    send("comments", CursorPage(Comment), {
      method: "GET",
      path: `${item(input.project, input.id)}/comments/`,
      query: {
        paginate: "cursor",
        per_page: input.limit,
        cursor: input.cursor,
        order_by: "-created_at",
        expand: "actor",
      },
    }).pipe(Effect.map(toSlice));

  const activities: PlaneApi["Service"]["activities"] = (identifier, id) =>
    send("activities", OffsetPage(Activity), {
      method: "GET",
      path: `${item(identifier, id)}/activities/`,
      query: { per_page: PAGE, expand: "actor" },
    }).pipe(Effect.map((page) => page.data));

  const attachments: PlaneApi["Service"]["attachments"] = (identifier, id) =>
    send("attachments", OffsetPage(Attachment), {
      method: "GET",
      path: `${item(identifier, id)}/attachments/`,
    }).pipe(Effect.map((page) => page.data));

  // v2 has no asset download; v1 answers with a signed URL instead of the file.
  const assetUrl: PlaneApi["Service"]["assetUrl"] = (assetId) =>
    send("assetUrl", Schema.Struct({ asset_url: Schema.String }), {
      method: "GET",
      version: "v1",
      path: `/assets/${encodeURIComponent(assetId)}/`,
    }).pipe(Effect.map((asset) => asset.asset_url));

  const createWorkItem: PlaneApi["Service"]["createWorkItem"] = (identifier, body) =>
    send("createWorkItem", Schema.Struct({ sequence_id: Schema.Number }), {
      method: "POST",
      path: `${project(identifier)}/work-items/`,
      body,
    });

  const updateWorkItem: PlaneApi["Service"]["updateWorkItem"] = (identifier, id, body) =>
    send("updateWorkItem", Schema.Unknown, {
      method: "PATCH",
      path: `${item(identifier, id)}/`,
      body,
    }).pipe(Effect.asVoid);

  const addComment: PlaneApi["Service"]["addComment"] = (identifier, id, comment) =>
    send("addComment", Schema.Unknown, {
      method: "POST",
      path: `${item(identifier, id)}/comments/`,
      body: {
        comment_html: comment.html,
        ...(comment.parentId === undefined ? {} : { parent_id: comment.parentId }),
      },
    }).pipe(Effect.asVoid);

  const commentPath = (identifier: string, id: string, commentId: string) =>
    `${item(identifier, id)}/comments/${encodeURIComponent(commentId)}/`;

  const updateComment: PlaneApi["Service"]["updateComment"] = (identifier, id, commentId, html) =>
    send("updateComment", Schema.Unknown, {
      method: "PATCH",
      path: commentPath(identifier, id, commentId),
      body: { comment_html: html },
    }).pipe(Effect.asVoid);

  const deleteComment: PlaneApi["Service"]["deleteComment"] = (identifier, id, commentId) =>
    send("deleteComment", Schema.Unknown, {
      method: "DELETE",
      path: commentPath(identifier, id, commentId),
    }).pipe(Effect.asVoid);

  return PlaneApi.of({
    workspace: storedWorkspace("workspace").pipe(Effect.map((workspace) => workspace.slug)),
    me,
    projects,
    states,
    labels,
    members,
    listWorkItems,
    getWorkItem,
    comments,
    activities,
    attachments,
    assetUrl,
    createWorkItem,
    updateWorkItem,
    addComment,
    updateComment,
    deleteComment,
  });
});
