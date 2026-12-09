import { describe, expect, it } from "vite-plus/test";

import { botFileAccess } from "./botFiles.ts";

const roots = {
  botFolder: "/home/user/.t3/bots/bot-1",
  attachmentsDir: "/home/user/.t3/attachments",
  botThreadSegment: "thread-bot",
  sep: "/",
};
const uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";

describe("botFileAccess", () => {
  it.each([
    ["/home/user/.t3/bots/bot-1/artifacts/report.md", "folder"],
    [`/home/user/.t3/attachments/thread-bot-${uuid}.png`, "attachment"],
    [`/home/user/.t3/attachments/thread-bot-${uuid}-pdf.pdf`, "attachment"],
    // Another bot's folder that shares the prefix, another thread's attachment, or a pending upload.
    ["/home/user/.t3/bots/bot-10/secret.txt", null],
    [`/home/user/.t3/attachments/thread-other-${uuid}.png`, null],
    [`/home/user/.t3/attachments/pending-${uuid}.png`, null],
    [`/home/user/.t3/attachments/nested/thread-bot-${uuid}.png`, null],
    ["/home/user/.ssh/id_ed25519", null],
  ])("%s is %s", (target, access) => {
    expect(botFileAccess({ ...roots, target })).toBe(access);
  });
});
