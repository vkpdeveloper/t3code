export const THREAD_FEED_MAINTAIN_SCROLL_AT_END = {
  animated: false,
  on: { dataChange: true, itemLayout: true, layout: true },
} as const;

// A bot's chat scrolls smoothly to a new row for this long after it arrives, then pins instantly
// again: a smooth scroll queues pins behind it, which would leave streamed text under the composer.
export const BOT_CHAT_END_GLIDE_MS = 500;
export const BOT_CHAT_MAINTAIN_SCROLL_AT_END_GLIDING = {
  ...THREAD_FEED_MAINTAIN_SCROLL_AT_END,
  animated: true,
} as const;

// Re-arm end following only at the end itself: a release short of it, such as pulling to
// load earlier activity, must not snap back to the end.
export const THREAD_FEED_MAINTAIN_SCROLL_AT_END_THRESHOLD = 0;
