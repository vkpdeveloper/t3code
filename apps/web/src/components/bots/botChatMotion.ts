// A message only enters with motion while it is new; history and remounts stay still.
const FRESH_MS = 4_000;
const ENTERED_KEPT = 500;
const entered = new Set<string>();

function claimEntrance(messageId: string, createdAt: string): boolean {
  const atMs = Date.parse(createdAt);
  if (!Number.isFinite(atMs) || Date.now() - atMs > FRESH_MS || entered.has(messageId)) {
    return false;
  }
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return false;
  if (entered.size > ENTERED_KEPT) entered.clear();
  entered.add(messageId);
  return true;
}

/**
 * The user's new message leaves the composer as a bar of its width and settles into its bubble.
 * One-shot: width and position run for a third of a second, then the bubble lays out as usual.
 */
export function sentBubbleRef(messageId: string, createdAt: string) {
  return (row: HTMLElement | null) => {
    if (row === null || !claimEntrance(messageId, createdAt)) return;
    const bubble = row.querySelector<HTMLElement>("[data-user-message-bubble]");
    const composer = document.querySelector<HTMLElement>(
      '[data-chat-composer-main-surface="true"]',
    );
    if (bubble === null || composer === null) return;
    const to = bubble.getBoundingClientRect();
    const from = composer.getBoundingClientRect();
    if (to.width === 0 || from.top <= to.top) return;
    bubble.animate(
      [
        {
          width: `${from.width}px`,
          translate: `${from.right - to.right}px ${from.top - to.top}px`,
        },
        { width: `${to.width}px`, translate: "0 0" },
      ],
      { duration: 340, easing: "cubic-bezier(0.32, 0.72, 0, 1)" },
    );
  };
}

/** A new reply opens out of a small pill at its corner (`.t3-bot-bubble-in`). */
export function replyBubbleEntrance(messageId: string, createdAt: string) {
  return (bubble: HTMLElement | null) => {
    if (bubble !== null && claimEntrance(messageId, createdAt)) {
      bubble.classList.add("t3-bot-bubble-in");
    }
  };
}
