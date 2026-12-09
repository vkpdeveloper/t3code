import { runAtomCommand, type AtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { ThreadId } from "@t3tools/contracts";

import { appAtomRegistry } from "~/rpc/atomRegistry";
import { threadEnvironment } from "~/state/threads";

type LinkIssueRequest =
  typeof threadEnvironment.linkIssue extends AtomCommand<infer Request, unknown, unknown>
    ? Request
    : never;

/**
 * Issues waiting for a draft thread to exist: a draft has no server thread to link until its
 * first message is sent. In memory only, so a reload before sending drops the link and the
 * prompt's issue URL is what remains.
 */
const pending = new Map<ThreadId, LinkIssueRequest>();

export function linkIssueOnFirstSend(request: LinkIssueRequest) {
  pending.set(request.input.threadId, request);
}

/** Best effort: the thread already exists, so a failed link is only logged. */
export function linkPendingIssue(threadId: ThreadId) {
  const request = pending.get(threadId);
  if (request === undefined) return;
  pending.delete(threadId);
  void runAtomCommand(appAtomRegistry, threadEnvironment.linkIssue, request, {
    reportFailure: false,
  }).then((result) => {
    if (result._tag === "Failure") console.warn("Failed to link the issue to its new thread.");
  });
}
