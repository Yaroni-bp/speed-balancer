import type { Schedule, ScheduleStatus, Weekday } from "@contracts";
import type { MessageKey } from "@/shared/i18n";

const MIN_PER_HOUR = 60;
const HOURS_PER_DAY = 24;
const TIME_RE = /^(\d{1,2}):?(\d{2})$/;

/** Contract order (0 = Monday … 6 = Sunday), unlike Date.getDay(). */
export const WEEKDAYS: readonly { day: Weekday; key: MessageKey }[] = [
  { day: 0, key: "schedule.day.mon" },
  { day: 1, key: "schedule.day.tue" },
  { day: 2, key: "schedule.day.wed" },
  { day: 3, key: "schedule.day.thu" },
  { day: 4, key: "schedule.day.fri" },
  { day: 5, key: "schedule.day.sat" },
  { day: 6, key: "schedule.day.sun" },
];

const pad = (n: number) => String(n).padStart(2, "0");

/** Minute of day as 24 h "HH:MM" (never AM/PM, whatever the locale). */
export const hhmm = (min: number): string =>
  `${pad(Math.floor(min / MIN_PER_HOUR))}:${pad(min % MIN_PER_HOUR)}`;

/** "01:00", "1:00" or "0100" → minute of day; null when it isn't a real time. */
export function parseTime(text: string): number | null {
  const m = TIME_RE.exec(text.trim());
  if (!m) return null;
  const h = Number(m[1]);
  const min = Number(m[2]);
  if (h >= HOURS_PER_DAY || min >= MIN_PER_HOUR) return null;
  return h * MIN_PER_HOUR + min;
}

export type ScheduleError = "sameTime" | "noDays";

export const ERROR_KEY: Record<ScheduleError, MessageKey> = {
  sameTime: "schedule.err.sameTime",
  noDays: "schedule.err.noDays",
};

/** The core rejects these too (`invalid_input`); the UI keeps them local and never sends them. */
export function validate(s: Schedule): ScheduleError | null {
  if (s.days.length === 0) return "noDays";
  if (s.startMin === s.stopMin) return "sameTime";
  return null;
}

/** Toggles one weekday, keeping the list sorted and unique. */
export function toggleDay(days: readonly Weekday[], day: Weekday): Weekday[] {
  const next = days.includes(day) ? days.filter((d) => d !== day) : [...days, day];
  return next.sort((a, b) => a - b);
}

/** What the toolbar button and the status bar show: off, waiting for the next start, or open until the stop. */
export type ScheduleView = { kind: "off" } | { kind: "next"; time: string } | { kind: "until"; time: string };

export function scheduleView(schedule: Schedule | undefined, status: ScheduleStatus | null): ScheduleView {
  if (!schedule?.enabled) return { kind: "off" };
  if (status?.open) return { kind: "until", time: hhmm(schedule.stopMin) };
  return { kind: "next", time: hhmm(schedule.startMin) };
}
