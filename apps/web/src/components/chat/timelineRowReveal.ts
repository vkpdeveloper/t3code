type TimelineRowRevealer = (rowId: string) => boolean;

const revealers = new Set<TimelineRowRevealer>();

/** A mounted timeline lends a way to scroll to one of its rows; the returned function takes it back. */
export function setTimelineRowRevealer(next: TimelineRowRevealer) {
  revealers.add(next);
  return () => {
    revealers.delete(next);
  };
}

/** Scrolls the timeline that holds this row to it. False when no mounted timeline holds it. */
export function revealTimelineRow(rowId: string): boolean {
  for (const reveal of revealers) {
    if (reveal(rowId)) return true;
  }
  return false;
}

/** Rings the row the timeline went to, once, so the eye finds it. */
export function flashTimelineRow(scroller: HTMLElement | null, rowId: string) {
  const row = scroller?.querySelector<HTMLElement>(`[data-timeline-row-id="${CSS.escape(rowId)}"]`);
  const target = row?.querySelector<HTMLElement>("[data-bot-ok-card]") ?? row;
  target?.animate(
    [{ boxShadow: "0 0 0 2px var(--ring)" }, { boxShadow: "0 0 0 2px transparent" }],
    { duration: 1_200, easing: "ease-in" },
  );
}
