import type {
  EnvironmentId,
  MessageId,
  ResponseContextRecord,
  ThreadId,
  TurnItemId,
} from "@t3tools/contracts";
import {
  createAssistantTextSelector,
  splitsSurrogatePair,
} from "@t3tools/shared/assistantCitations";
import { responseContextRecord } from "@t3tools/shared/composerContextReferences";

import { assistantMessagePlainText } from "./assistantCitationSelection";

// The agent rereads the rest by item id, so the opening only has to identify the response.
const REPLY_OPENING_LENGTH = 300;

/** The reply record for an assistant message: where it is and how it opens. */
export function assistantReplyRecord(input: {
  readonly environmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly messageId: MessageId;
  readonly itemId: TurnItemId;
  readonly markdown: string;
}): ResponseContextRecord | null {
  const text = assistantMessagePlainText(input.markdown);
  const start = text.length - text.trimStart().length;
  let end = Math.min(text.trimEnd().length, start + REPLY_OPENING_LENGTH);
  if (splitsSurrogatePair(text, end)) end -= 1;
  const selector = createAssistantTextSelector(text, start, end);
  if (selector === null) return null;
  return responseContextRecord({
    citation: {
      version: 1,
      environmentId: input.environmentId,
      threadId: input.threadId,
      messageId: input.messageId,
      ...selector,
    },
    itemId: input.itemId,
    subagents: [],
  });
}
