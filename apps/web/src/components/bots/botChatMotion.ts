// A message only enters with motion while it is new; history and remounts stay still.
const FRESH_MS = 4_000;
const ENTERED_KEPT = 500;
const entered = new Set<string>();

function claimEntrance(key: string, createdAt: string): boolean {
  const atMs = Date.parse(createdAt);
  if (!Number.isFinite(atMs) || Date.now() - atMs > FRESH_MS || entered.has(key)) {
    return false;
  }
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return false;
  if (entered.size > ENTERED_KEPT) entered.clear();
  entered.add(key);
  return true;
}

const SEND_MS = 320;
// How long a send origin waits for its bubble before the composer is the origin again.
const SEND_ORIGIN_MS = 1_000;
let sendOrigin: { readonly rect: DOMRect; readonly at: number } | null = null;

/** The next sent bubble flies from here instead of the composer, once. */
export function setSendOrigin(rect: DOMRect) {
  sendOrigin = { rect, at: performance.now() };
}

/** cubic-bezier(0.32, 0.72, 0, 1), solved for x by Newton's method; x(t) only rises. */
function sendEasing(x: number): number {
  const [x1, y1, x2, y2] = [0.32, 0.72, 0, 1];
  const bezier = (t: number, a: number, b: number) =>
    3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t ** 2 * b + t ** 3;
  let t = x;
  for (let step = 0; step < 6; step += 1) {
    const slope = 3 * (1 - t) ** 2 * x1 + 6 * (1 - t) * t * (x2 - x1) + 3 * t ** 2 * (1 - x2);
    t = Math.min(1, Math.max(0, t - (bezier(t, x1, x2) - x) / slope));
  }
  return bezier(t, y1, y2);
}

/**
 * The user's new message leaves the composer as a bar of its width and settles into its bubble.
 * A ghost outside the list flies instead of the bubble, so nothing in the list lays out per frame:
 * a text-free blob stretches between the two rects while the text, laid out once at the bubble's
 * width, only moves and fades in. The bubble stays hidden until the ghost lands on it.
 */
export function sentBubbleRef(messageId: string, createdAt: string) {
  return (row: HTMLElement | null) => {
    if (row === null || !claimEntrance(messageId, createdAt)) return;
    const doc = row.ownerDocument;
    const view = doc.defaultView;
    const origin = sendOrigin;
    sendOrigin = null;
    const from =
      origin !== null && performance.now() - origin.at < SEND_ORIGIN_MS
        ? origin.rect
        : doc
            .querySelector<HTMLElement>('[data-chat-composer-main-surface="true"]')
            ?.getBoundingClientRect();
    const bubbleSelector = `[data-message-id="${CSS.escape(messageId)}"] [data-user-message-bubble]`;
    const findBubble = () => doc.querySelector<HTMLElement>(bubbleSelector);
    let bubble = row.querySelector<HTMLElement>("[data-user-message-bubble]");
    if (view === null || from === undefined || bubble === null) return;
    // The list may still be scrolling the new row into view, so its place is not checked here.
    const to = bubble.getBoundingClientRect();
    if (to.width === 0) return;

    const style = view.getComputedStyle(bubble);
    const ghost = doc.createElement("div");
    ghost.setAttribute("aria-hidden", "true");
    ghost.inert = true;
    ghost.style.cssText =
      "position:fixed;inset:0;z-index:50;pointer-events:none;contain:layout paint style";
    const blob = doc.createElement("div");
    blob.style.cssText = `position:absolute;left:0;top:0;height:${to.height}px;border-radius:${style.borderRadius};background:${style.backgroundColor}`;
    const text = bubble.cloneNode(true) as HTMLElement;
    text.removeAttribute("data-user-message-bubble");
    text.style.cssText = `position:absolute;left:0;top:0;margin:0;width:${to.width}px;max-width:none;background:transparent;opacity:0`;
    ghost.append(blob, text);
    doc.body.append(ghost);

    // The quote over a reply follows the bubble once it lands.
    const quoteOf = (target: HTMLElement) =>
      target.parentElement
        ?.closest("[data-message-id]")
        ?.querySelector<HTMLElement>("[data-bot-reply-quote]");
    const hide = (target: HTMLElement) => {
      target.style.visibility = "hidden";
      quoteOf(target)?.style.setProperty("opacity", "0");
    };
    hide(bubble);
    const start = performance.now();
    // The list can scroll or remount the row mid-flight, so the target is read every frame.
    const fly = (now: number) => {
      if (!bubble?.isConnected) {
        bubble = findBubble();
        if (bubble === null) {
          ghost.remove();
          return;
        }
        hide(bubble);
      }
      const progress = Math.min(1, (now - start) / SEND_MS);
      const eased = sendEasing(progress);
      const target = bubble.getBoundingClientRect();
      const left = from.left + (target.left - from.left) * eased;
      const top = from.top + (target.top - from.top) * eased;
      blob.style.translate = `${left}px ${top}px`;
      blob.style.width = `${from.width + (target.width - from.width) * eased}px`;
      text.style.translate = `${left}px ${top}px`;
      text.style.opacity = String(Math.min(1, progress / 0.4));
      if (progress < 1) {
        view.requestAnimationFrame(fly);
        return;
      }
      bubble.style.visibility = "";
      ghost.remove();
      const quote = quoteOf(bubble);
      if (quote) {
        quote.style.opacity = "";
        quote.animate(
          [
            { opacity: 0, translate: "0 6px" },
            { opacity: 1, translate: "0 0" },
          ],
          { duration: 180, delay: 60, easing: "ease-out", fill: "backwards" },
        );
      }
    };
    fly(start);
  };
}

/** A new session pill rises in after the ones before it (`.t3-bot-rise-in`). */
export function riseEntrance(key: string, createdAt: string, delayMs: number) {
  return (element: HTMLElement | null) => {
    if (element !== null && claimEntrance(key, createdAt)) {
      element.style.animationDelay = `${delayMs}ms`;
      element.classList.add("t3-bot-rise-in");
    }
  };
}

/** A new reply rises and grows from its bottom-left corner (`.t3-bot-bubble-in`). */
export function replyBubbleEntrance(messageId: string, createdAt: string) {
  return (bubble: HTMLElement | null) => {
    if (bubble !== null && claimEntrance(messageId, createdAt)) {
      bubble.classList.add("t3-bot-bubble-in");
    }
  };
}
