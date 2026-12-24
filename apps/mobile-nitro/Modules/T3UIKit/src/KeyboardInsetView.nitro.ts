import { Android, iOS } from "nitro-core";
import type { View } from "nitro-ui-renderer/hybrids";

export * from "#nitro/KeyboardInsetView";

/**
 * Keeps a screen clear of the keyboard in UIKit's layout pass on `keyboardLayoutGuide`, so it moves
 * with the keyboard's curve and interactive dismissal: the last child rides the keyboard, and the first
 * scroll view inside gains the overlap plus that child's height as inset. Lay out for no keyboard.
 */
@iOS({ language: "swift", implementation: { className: "HybridKeyboardInsetView" } })
@Android({ language: "kotlin", implementation: { className: "HybridKeyboardInsetView" } })
export declare class KeyboardInsetView extends View {
  public constructor();
  /**
   * Pins the scroll view (a List) to its end like a chat: it opens there, follows new content while
   * resting there, and shows a scroll-to-latest button once scrolled away.
   */
  anchorsToEnd: boolean;
  /** What a screen reader says for the scroll-to-latest button. */
  endButtonLabel: string;
  /**
   * Raises the other children by this fraction of what the last child and the keyboard cover, so
   * content placed part-way down the full height keeps that place in the space left. 0 leaves them.
   */
  contentRise: number;
  /**
   * A small count on the scroll-to-latest button, such as a chat's new replies; an empty `text`
   * removes it. Colors as `#RRGGBB[AA]`.
   */
  setEndBadge(text: string, background: string, foreground: string): void;
  /** Called when the scroll-to-latest button appears or goes, as the reader leaves or reaches the end. */
  setOnEndButtonShown(listener: ((shown: boolean) => void) | undefined): void;
  /** Goes back to the end, as the scroll-to-latest button does, and follows new content again. */
  scrollToEnd(): void;
  /**
   * Whether the list rests at its end with more above than fits, so that rows folding away above its
   * last row leave that row in place.
   */
  restsAtEnd(): boolean;
}
