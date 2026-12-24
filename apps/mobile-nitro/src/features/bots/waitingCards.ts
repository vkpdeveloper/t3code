import type { ViewRef } from "nitro-ui-renderer";

const CHECK_EVERY_MS = 120;
/** How much of a card has to show for the reader to have it in view. */
const SEEN_HEIGHT = 32;

/**
 * Where a chat's waiting "needs your OK" cards are. The list draws them and scrolls; the button
 * over the composer, outside the list, shows while none is in view and goes to one.
 */
export interface WaitingCards {
  /** A card's row drew; call the result when it goes. */
  readonly mount: (cardId: string, view: ViewRef) => () => void;
  /** The list scrolled or its rows changed. */
  readonly moved: () => void;
  readonly subscribe: (listener: () => void) => () => void;
  readonly inView: (cardId: string, top: number, bottom: number) => boolean;
  /** The list says how it scrolls to a card; call the result when that no longer holds. */
  readonly onJump: (scrollTo: (cardId: string) => void) => () => void;
  readonly jump: (cardId: string) => void;
}

export function createWaitingCards(): WaitingCards {
  const views = new Map<string, ViewRef>();
  const listeners = new Set<() => void>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let scrollTo: ((cardId: string) => void) | null = null;
  return {
    mount: (cardId, view) => {
      views.set(cardId, view);
      return () => {
        if (views.get(cardId) === view) views.delete(cardId);
      };
    },
    moved: () => {
      if (timer !== null || listeners.size === 0) return;
      timer = setTimeout(() => {
        timer = null;
        for (const listener of listeners) listener();
      }, CHECK_EVERY_MS);
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    inView: (cardId, top, bottom) => {
      const frame = views.get(cardId)?.getFrameInWindow();
      // A cell the list keeps for reuse is in no window and measures from its own top, at 0.
      if (frame === undefined || frame.height === 0 || frame.y === 0) return false;
      return frame.y + frame.height > top + SEEN_HEIGHT && frame.y < bottom - SEEN_HEIGHT;
    },
    onJump: (next) => {
      scrollTo = next;
      return () => {
        if (scrollTo === next) scrollTo = null;
      };
    },
    jump: (cardId) => scrollTo?.(cardId),
  };
}
