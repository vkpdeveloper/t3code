import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { getMessages, msg } from "gt-react";

import { type DraftIssueLink, type DraftId, useComposerDraftStore } from "~/composerDraftStore";
import { appAtomRegistry } from "~/rpc/atomRegistry";
import { threadEnvironment } from "~/state/threads";
import { toastManager } from "../ui/toast";

/**
 * A draft has no server thread to link until its first message is sent, so the issue rides on
 * the draft, which survives a reload, and its thread links it once started.
 */
export function linkIssueOnFirstSend(draftId: DraftId, link: DraftIssueLink) {
  useComposerDraftStore.getState().setDraftThreadContext(draftId, { issueLink: link });
}

/** Read before the send: the draft is finalized away once its thread exists. */
export function draftIssueLink(draftId: DraftId | null) {
  if (draftId === null) return undefined;
  return useComposerDraftStore.getState().getDraftSession(draftId)?.issueLink;
}

/** The thread already exists, so a failed link only says so; the issue panel can link it again. */
export function linkStartedThreadIssue(
  environmentId: EnvironmentId,
  threadId: ThreadId,
  link: DraftIssueLink,
) {
  void runAtomCommand(
    appAtomRegistry,
    threadEnvironment.linkIssue,
    { environmentId, input: { ...link, threadId, source: "manual" } },
    { reportFailure: false },
  ).then(async (result) => {
    if (result._tag === "Failure") {
      const m = await getMessages();
      toastManager.add({
        type: "error",
        title: m(msg("Could not link the issue to its new thread")),
      });
    }
  });
}
