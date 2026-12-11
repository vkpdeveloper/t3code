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
