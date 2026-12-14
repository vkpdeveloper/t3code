import type { LegendListRef } from "@legendapp/list/react";

const FAR_VIEWPORTS = 1.5;
const GLIDE_PX = 200;

type ListTarget = { readonly offset: number } | Parameters<LegendListRef["scrollToIndex"]>[0];

/**
 * Smooth-scrolls a virtualized list to a row or offset. A long smooth scroll mounts and measures
 * rows on the way, which moves its target, so it lands late or overshoots. A far target is jumped
 * to instantly, stopping just short, and only the rest glides.
 */
export async function glideListTo(list: LegendListRef, target: ListTarget): Promise<void> {
  const animated = !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (animated) {
    const { scroll, scrollLength, positionAtIndex } = list.getState();
    const node = list.getScrollableNode();
    const maxScroll = node ? node.scrollHeight - node.clientHeight : Infinity;
    const wanted =
      "offset" in target ? target.offset : positionAtIndex(target.index) - (target.viewOffset ?? 0);
    const destination = Math.max(0, Math.min(maxScroll, wanted));
    const distance = destination - scroll;
    if (Math.abs(distance) > FAR_VIEWPORTS * scrollLength) {
      await list.scrollToOffset({
        offset: destination - Math.sign(distance) * GLIDE_PX,
        animated: false,
      });
    }
  }
  return "offset" in target
    ? list.scrollToOffset({ offset: target.offset, animated })
    : list.scrollToIndex({ ...target, animated });
}
