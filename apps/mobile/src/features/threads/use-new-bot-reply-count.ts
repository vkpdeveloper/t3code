import type { ThreadFeedEntry } from "@t3tools/client-runtime/work-log/thread-feed";
import { useState } from "react";

// The bot's bubbles in its chat: its messages and the words it sent with `send_to_user`.
function isBotReply(entry: ThreadFeedEntry) {
  if (entry.type === "sent-message") return entry.text.trim() !== "";
  if (entry.type !== "message" || entry.message.role !== "assistant") return false;
  return entry.message.text.trim() !== "" || entry.message.attachments.length > 0;
}

/**
 * The bot's replies that landed below while the reader is scrolled up in its chat: those newer
 * than the feed's newest entry when they left the end, so history loaded above never counts.
 */
export function useNewBotReplyCount(feed: ReadonlyArray<ThreadFeedEntry>, counting: boolean) {
  const [leftEndAt, setLeftEndAt] = useState<string | null>(null);
  if (counting && leftEndAt === null) {
    setLeftEndAt(
      feed.reduce((newest, entry) => (entry.createdAt > newest ? entry.createdAt : newest), ""),
    );
  } else if (!counting && leftEndAt !== null) {
    setLeftEndAt(null);
  }
  if (!counting || leftEndAt === null) return 0;
  return feed.filter((entry) => entry.createdAt > leftEndAt && isBotReply(entry)).length;
}
