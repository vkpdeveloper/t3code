import type { MessageId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import {
  createAssistantTextSelector,
  splitsSurrogatePair,
} from "@t3tools/shared/assistantCitations";
import { botReplyExcerpt } from "@t3tools/shared/botNotifications";
import { responseContextRecord } from "@t3tools/shared/composerContextReferences";

// The agent rereads the rest by item id, so the opening only has to identify the message.
const REPLY_OPENING_LENGTH = 300;

/** The reply record for a message, the bot's or with `author` the user's own. */
export function messageReplyRecord(input: {
  readonly threadRef: ScopedThreadRef;
  readonly messageId: MessageId;
  readonly itemId: TurnItemId;
  readonly markdown: string;
  readonly author?: "user";
}): ResponseContextRecord | null {
  const text = botReplyExcerpt(input.markdown, Number.POSITIVE_INFINITY);
  if (text === null) return null;
  let end = Math.min(text.length, REPLY_OPENING_LENGTH);
  if (splitsSurrogatePair(text, end)) end -= 1;
  const selector = createAssistantTextSelector(text, 0, end);
  if (selector === null) return null;
  return responseContextRecord({
    citation: {
      version: 1,
      environmentId: input.threadRef.environmentId,
      threadId: input.threadRef.threadId,
      messageId: input.messageId,
      ...selector,
    },
    itemId: input.itemId,
    ...(input.author === undefined ? {} : { author: input.author }),
    subagents: [],
  });
}
