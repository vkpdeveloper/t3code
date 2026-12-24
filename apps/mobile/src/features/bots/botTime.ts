import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useNowMinuteMs } from "../../lib/clock";

const TIME = { hour: "numeric", minute: "2-digit" } as const;
const DATE = { month: "short", day: "numeric" } as const;
const OPTIONS = {
  time: TIME,
  date: DATE,
  dateTime: { ...DATE, ...TIME },
  exact: { weekday: "long", ...DATE, ...TIME },
  weekday: { weekday: "long" },
  shortWeekday: { weekday: "short" },
  weekdayTime: { weekday: "short", ...TIME },
} as const satisfies Record<string, Intl.DateTimeFormatOptions>;

// One formatter per locale; Hermes pays tens of milliseconds to build one.
const formatters = new Map<string, Intl.DateTimeFormat>();

export function formatBotDate(
  kind: keyof typeof OPTIONS,
  locale: string,
  date: Date,
  timeZone?: "UTC",
): string {
  const key = `${kind}:${timeZone ?? ""}:${locale}`;
  let formatter = formatters.get(key);
  if (formatter === undefined) {
    formatter = new Intl.DateTimeFormat(locale, { ...OPTIONS[kind], timeZone });
    formatters.set(key, formatter);
  }
  return formatter.format(date);
}

/** Whole local days from `date` to `today`. */
export function daysBefore(date: Date, today: Date): number {
  const day = (at: Date) =>
    Date.UTC(at.getFullYear(), at.getMonth(), at.getDate()) / (24 * 60 * 60 * 1_000);
  return day(today) - day(date);
}

/** A moment ahead: its time today, with its weekday within a week, else with its date. */
export function formatUpcomingTime(locale: string, at: Date, nowMs: number): string {
  const days = -daysBefore(at, new Date(nowMs));
  const kind = days === 0 ? "time" : days > 0 && days < 7 ? "weekdayTime" : "dateTime";
  return formatBotDate(kind, locale, at);
}

/** A moment in short: only its time while it is today. */
export function useBotTimeLabel(): (at: string) => string {
  const locale = useFormattingLocale();
  const today = new Date(useNowMinuteMs());
  return (at) => {
    const date = new Date(at);
    return formatBotDate(daysBefore(date, today) === 0 ? "time" : "dateTime", locale, date);
  };
}
