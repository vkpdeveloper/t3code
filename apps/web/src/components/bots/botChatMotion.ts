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
// The --ease-drawer curve, repeated because Web Animations cannot read CSS variables.
const SEND_EASING = "cubic-bezier(0.32, 0.72, 0, 1)";
// How long a send origin waits for its bubble before the composer is the origin again.
const SEND_ORIGIN_MS = 1_000;
// How long a landed ghost waits for a bubble the list is still scrolling into place.
const LAND_WAIT_MS = 150;
let sendOrigin: { readonly rect: DOMRect; readonly at: number } | null = null;

/** The next sent bubble flies from here instead of the composer, once. */
export function setSendOrigin(rect: DOMRect) {
  sendOrigin = { rect, at: performance.now() };
}

interface Place {
  readonly left: number;
  readonly top: number;
  readonly width: number;
}

function scrollerOf(element: HTMLElement): HTMLElement | null {
  const view = element.ownerDocument.defaultView!;
  for (let node = element.parentElement; node; node = node.parentElement) {
    const { overflowY } = view.getComputedStyle(node);
    if (overflowY === "auto" || overflowY === "scroll") return node;
  }
  return null;
}

/** Where the bubble comes to rest: a list near its end is about to scroll the rest of the way. */
function restingPlace(bubble: HTMLElement, scroller: HTMLElement | null): Place {
  const rect = bubble.getBoundingClientRect();
  const remaining =
    scroller === null ? 0 : scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop;
  const scrolls = scroller !== null && remaining > 0 && remaining <= scroller.clientHeight;
  return { left: rect.left, top: rect.top - (scrolls ? remaining : 0), width: rect.width };
}

// Keyed by the computed color, so a theme change misses the cache instead of reading stale.
const opaqueColors = new Map<string, { readonly color: string; readonly alpha: number }>();

/** The color without its alpha, which the blob's layers take as one, so their overlaps don't show. */
function opaqueColor(doc: Document, color: string) {
  const cached = opaqueColors.get(color);
  if (cached) return cached;
  const context = doc.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (context === null) return { color, alpha: 1 };
  context.fillStyle = color;
  context.fillRect(0, 0, 1, 1);
  const [red = 0, green = 0, blue = 0, alpha = 255] = context.getImageData(0, 0, 1, 1).data;
  const opaque = { color: `rgb(${red} ${green} ${blue})`, alpha: alpha / 255 };
  opaqueColors.set(color, opaque);
  return opaque;
}

/**
 * The new message leaves the composer as a bar and settles into its bubble. A ghost outside the
 * list flies on the compositor (transform and opacity only), so a busy main thread can't stall it;
 * round caps around a stretched 1px middle keep its corners round, and the bubble shows on landing.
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
    let bubble = row.querySelector<HTMLElement>("[data-user-message-bubble]");
    if (view === null || from === undefined || bubble === null) return;
    const scroller = scrollerOf(bubble);
    let target = restingPlace(bubble, scroller);
    const height = bubble.getBoundingClientRect().height;
    if (target.width === 0) return;

    const style = view.getComputedStyle(bubble);
    const radius = Math.max(
      ...[
        style.borderTopLeftRadius,
        style.borderTopRightRadius,
        style.borderBottomLeftRadius,
        style.borderBottomRightRadius,
      ].map((value) => Number.parseFloat(value) || 0),
    );
    // Each cap reaches past its corner, so the middle can overlap it without a seam.
    const cap = Math.min(2 * radius, Math.min(from.width, target.width) / 2);
    const fill = opaqueColor(doc, style.backgroundColor);
    const layer = (css: string) => {
      const element = doc.createElement("div");
      element.style.cssText = `position:absolute;left:0;top:0;${css}`;
      return element;
    };
    const ghost = layer("position:fixed;inset:0;z-index:50;pointer-events:none;contain:strict");
    ghost.setAttribute("aria-hidden", "true");
    ghost.inert = true;
    const piece = `height:${height}px;background:${fill.color};transform-origin:0 0`;
    const leftCap = layer(
      `${piece};width:${cap}px;border-radius:${style.borderTopLeftRadius} 0 0 ${style.borderBottomLeftRadius}`,
    );
    const rightCap = layer(
      `${piece};width:${cap}px;border-radius:0 ${style.borderTopRightRadius} ${style.borderBottomRightRadius} 0`,
    );
    const middle = layer(`${piece};width:1px`);
    const blob = layer(`opacity:${fill.alpha}`);
    blob.append(middle, leftCap, rightCap);
    const text = bubble.cloneNode(true) as HTMLElement;
    text.removeAttribute("data-user-message-bubble");
    text.style.cssText = `position:absolute;left:0;top:0;margin:0;width:${target.width}px;max-width:none;background:transparent;visibility:visible`;
    ghost.append(blob, text);
    doc.body.append(ghost);

    const transforms = ({ left, top, width }: Place) => [
      `translate(${left}px, ${top}px)`,
      `translate(${left + width - cap}px, ${top}px)`,
      `translate(${left + cap / 2}px, ${top}px) scaleX(${width - cap})`,
      `translate(${left}px, ${top}px)`,
    ];
    const start = transforms(from);
    const flight = [leftCap, rightCap, middle, text].map((element, index) =>
      element.animate([{ transform: start[index]! }, { transform: transforms(target)[index]! }], {
        duration: SEND_MS,
        easing: SEND_EASING,
        fill: "both",
      }),
    );
    text.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: SEND_MS * 0.4,
      fill: "both",
    });
    const aimAt = (place: Place) => {
      target = place;
      const end = transforms(place);
      flight.forEach((animation, index) =>
        (animation.effect as KeyframeEffect).setKeyframes([
          { transform: start[index]! },
          { transform: end[index]! },
        ]),
      );
    };

    // The quote over a reply follows the bubble once it lands.
    const quoteOf = (element: HTMLElement) =>
      element.parentElement
        ?.closest("[data-message-id]")
        ?.querySelector<HTMLElement>("[data-bot-reply-quote]");
    const hide = (element: HTMLElement) => {
      element.style.visibility = "hidden";
      quoteOf(element)?.style.setProperty("opacity", "0");
    };
    hide(bubble);
    const liveBubble = () => {
      if (bubble?.isConnected) return bubble;
      bubble = doc.querySelector<HTMLElement>(
        `[data-message-id="${CSS.escape(messageId)}"] [data-user-message-bubble]`,
      );
      if (bubble !== null) hide(bubble);
      return bubble;
    };
    let landed = false;
    const retarget = () => {
      const current = liveBubble();
      if (current === null) {
        swap();
        return;
      }
      const place = restingPlace(current, scroller);
      if (
        Math.abs(place.left - target.left) > 0.5 ||
        Math.abs(place.top - target.top) > 0.5 ||
        Math.abs(place.width - target.width) > 0.5
      ) {
        aimAt(place);
      }
    };
    // The flight re-aims when the list scrolls the bubble into place, or swaps in a new bubble
    // element; measuring every frame would force a layout per frame while the list settles.
    const onScroll = () => {
      if (!landed) retarget();
    };
    scroller?.addEventListener("scroll", onScroll, { passive: true });
    const watch = () => {
      if (landed) return;
      if (bubble?.isConnected !== true) retarget();
      view.requestAnimationFrame(watch);
    };
    view.requestAnimationFrame(watch);
    const swap = () => {
      landed = true;
      scroller?.removeEventListener("scroll", onScroll);
      ghost.remove();
      if (bubble === null) return;
      bubble.style.visibility = "";
      const quote = quoteOf(bubble);
      if (!quote) return;
      quote.style.opacity = "";
      quote.animate(
        [
          { opacity: 0, transform: "translateY(6px)" },
          { opacity: 1, transform: "none" },
        ],
        { duration: 180, delay: 60, easing: "ease-out", fill: "backwards" },
      );
    };
    // Lands once the bubble is where the ghost stopped, so the swap shows no jump.
    void Promise.all(flight.map((animation) => animation.finished)).then(() => {
      const landedAt = performance.now();
      const land = () => {
        const current = liveBubble();
        if (current === null) {
          swap();
          return;
        }
        const rect = current.getBoundingClientRect();
        const aligned =
          Math.abs(rect.left - target.left) <= 1 && Math.abs(rect.top - target.top) <= 1;
        if (aligned || performance.now() - landedAt > LAND_WAIT_MS) swap();
        else view.requestAnimationFrame(land);
      };
      land();
    }, swap);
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
