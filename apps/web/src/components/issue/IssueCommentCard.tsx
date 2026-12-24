import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { IssueComment, IssueReaction, IssueRef } from "@t3tools/contracts/issue";
import { msg, useGT, useMessages } from "gt-react";
import { EllipsisIcon, PencilIcon, ReplyIcon, Trash2Icon } from "~/lib/icons";
import { useState } from "react";

import { useOpenLink } from "~/browser/useOpenLink";
import { requestConfirmDialog } from "~/confirmDialog";
import { cn } from "~/lib/utils";
import { issueEnvironment } from "~/state/issues";
import { useAtomCommand } from "~/state/use-atom-command";
import { RelativeTime } from "~/components/RelativeTime";

import { Badge } from "../ui/badge";
import { Button, InlineButton } from "../ui/button";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { toastManager } from "../ui/toast";
import { PullRequestCommentBody } from "../pullRequest/PullRequestCommentBody";
import { PullRequestMarkdownEditor } from "../pullRequest/PullRequestMarkdownEditor";
import type { PullRequestCompletionScope } from "../pullRequest/PullRequestMarkdownTextarea";
import { readableFailure } from "../pullRequest/pullRequestDetail.logic";
import { PullRequestActorLabel, PullRequestMetaLine } from "../pullRequest/pullRequestPresentation";
import { ReactionBar } from "../pullRequest/PullRequestReactions";

export function IssueReactionBar({
  reactions,
  canReact,
  subjectId,
  environmentId,
  reference,
}: {
  reactions: ReadonlyArray<IssueReaction>;
  canReact: boolean;
  subjectId?: string | undefined;
  environmentId: EnvironmentId;
  reference: IssueRef;
}) {
  const react = useAtomCommand(issueEnvironment.react, { reportFailure: false });
  return (
    <ReactionBar
      reactions={reactions}
      canReact={canReact}
      onReact={async (content, reacted) => {
        const result = await react({
          environmentId,
          input: {
            ...reference,
            ...(subjectId === undefined ? {} : { subjectId }),
            content,
            reacted,
          },
        });
        return result._tag !== "Failure";
      }}
    />
  );
}

/** One comment of an issue's activity: its header, body or editor, reactions, and its replies. */
export function IssueCommentCard({
  comment,
  replies = [],
  environmentId,
  reference,
  cwd,
  threadRef,
  expandedKey,
  canWrite,
  completionScope,
  canReact,
  onReply,
}: {
  comment: IssueComment;
  /** Comments answering this one, oldest first; rendered inside its card. */
  replies?: ReadonlyArray<IssueComment> | undefined;
  environmentId: EnvironmentId;
  reference: IssueRef;
  cwd: string;
  threadRef: ScopedThreadRef | null;
  expandedKey: string;
  /** The viewer may write comments here at all. */
  canWrite: boolean;
  completionScope: PullRequestCompletionScope | null;
  canReact: boolean;
  /** Absent where this comment cannot be answered. */
  onReply?: ((comment: IssueComment) => void) | undefined;
}) {
  return (
    <article
      className={cn(
        "group/comment flex flex-col gap-2 rounded-lg border border-border/60 p-3",
        comment.internal && "border-warning/32 bg-warning-surface",
      )}
    >
      <CommentContent
        comment={comment}
        environmentId={environmentId}
        reference={reference}
        cwd={cwd}
        threadRef={threadRef}
        expandedKey={expandedKey}
        canWrite={canWrite}
        completionScope={completionScope}
        canReact={canReact}
        onReply={onReply}
      />
      {replies.length > 0 ? (
        <div className="mt-1 flex flex-col gap-3 border-l-2 border-border/60 pl-3">
          {replies.map((reply) => (
            <div key={reply.id} className="group/comment flex flex-col gap-2">
              <CommentContent
                comment={reply}
                environmentId={environmentId}
                reference={reference}
                cwd={cwd}
                threadRef={threadRef}
                expandedKey={`${expandedKey}:${reply.id}`}
                canWrite={canWrite}
                completionScope={completionScope}
                canReact={canReact}
              />
            </div>
          ))}
        </div>
      ) : null}
    </article>
  );
}

function CommentContent({
  comment,
  environmentId,
  reference,
  cwd,
  threadRef,
  expandedKey,
  canWrite,
  completionScope,
  canReact,
  onReply,
}: {
  comment: IssueComment;
  environmentId: EnvironmentId;
  reference: IssueRef;
  cwd: string;
  threadRef: ScopedThreadRef | null;
  expandedKey: string;
  canWrite: boolean;
  completionScope: PullRequestCompletionScope | null;
  canReact: boolean;
  onReply?: ((comment: IssueComment) => void) | undefined;
}) {
  const gt = useGT();
  const messages = useMessages();
  const openLink = useOpenLink(threadRef);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const updateComment = useAtomCommand(issueEnvironment.updateComment, { reportFailure: false });
  const deleteComment = useAtomCommand(issueEnvironment.deleteComment, { reportFailure: false });
  const editable = canWrite && comment.viewerCanEdit === true;

  const save = async (body: string) => {
    setBusy(true);
    const result = await updateComment({
      environmentId,
      input: { ...reference, commentId: comment.id, body },
    });
    setBusy(false);
    if (result._tag === "Failure") {
      toastManager.add({
        type: "error",
        title: messages(msg("Could not save the comment")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          messages(msg("The tracker refused it.")),
        ),
      });
      return;
    }
    setEditing(false);
  };

  const remove = async () => {
    const confirmed = await requestConfirmDialog(gt`Delete this comment?`, {
      variant: "destructive",
      confirmLabel: gt`Delete`,
    });
    if (confirmed !== true) return;
    setBusy(true);
    const result = await deleteComment({
      environmentId,
      input: { ...reference, commentId: comment.id },
    });
    setBusy(false);
    if (result._tag === "Failure") {
      toastManager.add({
        type: "error",
        title: messages(msg("Could not delete the comment")),
        description: readableFailure(
          squashAtomCommandFailure(result),
          messages(msg("The tracker refused it.")),
        ),
      });
    }
  };

  return (
    <>
      <h3 className="flex min-w-0 items-center gap-2">
        <PullRequestMetaLine className="min-w-0 flex-1 text-xs text-muted-foreground">
          <PullRequestActorLabel actor={comment.author} />
          {comment.internal ? (
            <Badge size="sm" variant="warning">
              {gt`Internal note`}
            </Badge>
          ) : null}
          {comment.url ? (
            <InlineButton
              tone="muted"
              render={<a href={comment.url} target="_blank" rel="noopener noreferrer" />}
              onClick={(event) => {
                event.preventDefault();
                void openLink(comment.url!, { event }).catch(console.error);
              }}
            >
              <RelativeTime timestamp={comment.createdAt} />
            </InlineButton>
          ) : (
            <span>
              <RelativeTime timestamp={comment.createdAt} />
            </span>
          )}
          {comment.editedAt !== undefined ? (
            <span>{gt({ context: "a comment was rewritten" })`edited`}</span>
          ) : null}
        </PullRequestMetaLine>
        {!editing && (onReply !== undefined || editable) ? (
          <span className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity pointer-coarse:opacity-100 group-focus-within/comment:opacity-100 group-hover/comment:opacity-100 motion-reduce:transition-none">
            {onReply !== undefined ? (
              <Button
                size="icon-xs"
                variant="ghost-muted"
                aria-label={gt`Reply`}
                disabled={busy}
                onClick={() => onReply(comment)}
              >
                <ReplyIcon aria-hidden className="size-3.5" />
              </Button>
            ) : null}
            {editable ? (
              <Menu>
                <MenuTrigger
                  render={
                    <Button
                      size="icon-xs"
                      variant="ghost-muted"
                      aria-label={gt`Comment actions`}
                      disabled={busy}
                    />
                  }
                >
                  <EllipsisIcon aria-hidden className="size-3.5" />
                </MenuTrigger>
                <MenuPopup align="end">
                  <MenuItem onClick={() => setEditing(true)}>
                    <PencilIcon aria-hidden />
                    {gt`Edit`}
                  </MenuItem>
                  <MenuItem variant="destructive" onClick={() => void remove()}>
                    <Trash2Icon aria-hidden />
                    {gt`Delete`}
                  </MenuItem>
                </MenuPopup>
              </Menu>
            ) : null}
          </span>
        ) : null}
      </h3>
      {editing ? (
        <PullRequestMarkdownEditor
          value={comment.body}
          cwd={cwd}
          environmentId={environmentId}
          completionScope={completionScope}
          threadRef={threadRef}
          label={gt`Edit comment`}
          saving={busy}
          onSave={(body) => void save(body)}
          onCancel={() => setEditing(false)}
        />
      ) : (
        <PullRequestCommentBody
          expandedKey={expandedKey}
          text={comment.body}
          cwd={cwd}
          environmentId={environmentId}
          threadRef={threadRef}
        />
      )}
      {comment.reactions !== undefined ? (
        <IssueReactionBar
          reactions={comment.reactions}
          canReact={canReact}
          subjectId={comment.id}
          environmentId={environmentId}
          reference={reference}
        />
      ) : null}
    </>
  );
}
