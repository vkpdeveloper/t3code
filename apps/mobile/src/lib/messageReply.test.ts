import { EnvironmentId, MessageId, ThreadId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import {
  formatComposerContextReference,
  leadingReply,
  projectComposerContextForProvider,
} from "@t3tools/shared/composerContextReferences";
import * as Schema from "effect/Schema";
import { expect, it } from "vite-plus/test";

import { messageReplyRecord } from "./messageReply";

const isResponseRecord = Schema.is(ResponseContextRecord);

it("sends a reply the agent can find, and splits it back off the sent message", () => {
  const record = messageReplyRecord({
    environmentId: EnvironmentId.make("env"),
    threadId: ThreadId.make("thread"),
    messageId: MessageId.make("message"),
    itemId: TurnItemId.make("item"),
    markdown: `  **#204** keeps the phone quiet.\n\n- one\n- two ${"word ".repeat(100)}`,
  });
  expect(record).not.toBeNull();
  expect(isResponseRecord(record)).toBe(true);
  // The opening is the text as read, not its Markdown, and stays short.
  expect(record!.citation.text.startsWith("#204 keeps the phone quiet.\none\ntwo")).toBe(true);
  expect(record!.citation.text.length).toBeLessThanOrEqual(300);

  const sent = `${formatComposerContextReference(record!)} Merge when green`;
  const context = { version: 1 as const, records: [record!] };
  expect(leadingReply(sent, context)).toEqual({ reply: record, text: "Merge when green" });
  expect(leadingReply(`Re ${sent}`, context)).toBeNull();
  expect(projectComposerContextForProvider({ text: sent, records: context.records })).toContain(
    "The user is replying to this earlier response of yours.",
  );

  const own = messageReplyRecord({
    environmentId: EnvironmentId.make("env"),
    threadId: ThreadId.make("thread"),
    messageId: MessageId.make("mine"),
    itemId: TurnItemId.make("mine-item"),
    markdown: "Ship **it** tonight",
    author: "user",
  });
  expect(isResponseRecord(own)).toBe(true);
  expect(own!.citation.text).toBe("Ship it tonight");
  expect(
    projectComposerContextForProvider({
      text: `${formatComposerContextReference(own!)} Hi`,
      records: [own!],
    }),
  ).toContain("earlier message of their own");
});
