// One formatter per locale; Hermes pays tens of milliseconds to build one.
const formatters = new Map<string, Intl.DateTimeFormat>();

export function dateFormatter(locale: string, key: string, options: Intl.DateTimeFormatOptions) {
  const cacheKey = `${key}:${locale}`;
  let cached = formatters.get(cacheKey);
  if (cached === undefined) {
    cached = new Intl.DateTimeFormat(locale, options);
    formatters.set(cacheKey, cached);
  }
  return cached;
}

/** Such as "14:05". */
export const clockTime = (locale: string, at: Date) =>
  dateFormatter(locale, "time", { hour: "numeric", minute: "2-digit" }).format(at);

/** Such as "24 Dec 2026, 14:05". */
export const exactTime = (locale: string, at: Date) =>
  dateFormatter(locale, "exact", { dateStyle: "medium", timeStyle: "short" }).format(at);

const DAY_MS = 24 * 60 * 60 * 1_000;
const dayNumber = (date: Date) =>
  Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS;

/** Whole days from `from` to `to` on the user's calendar; negative when `to` came first. */
export const daysBetween = (from: Date, to: Date) => dayNumber(to) - dayNumber(from);

/** A moment to come: "15:00" today, "Fri 15:00" this week, else "2 Jan, 15:00". */
export function upcomingTime(locale: string, at: Date, nowMs: number): string {
  const days = daysBetween(new Date(nowMs), at);
  if (days === 0) return clockTime(locale, at);
  return dateFormatter(
    locale,
    days > 0 && days < 7 ? "weekday-time" : "date-time",
    days > 0 && days < 7
      ? { weekday: "short", hour: "numeric", minute: "2-digit" }
      : { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" },
  ).format(at);
}
