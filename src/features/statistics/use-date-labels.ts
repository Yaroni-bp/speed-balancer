import { useMemo } from "react";
import { localeOf, useT } from "@/shared/i18n";
import { type ChartBucket, isLabelled, WEEK } from "./model";

interface AxisLabel {
  line1: string;
  /** 7d only: short weekday, or "Сьогодні" on the last bucket. */
  line2: string | null;
  today: boolean;
}

interface DateLabels {
  /** X-axis text under bucket `i` (caller decides which buckets are labelled). */
  axis: (buckets: ChartBucket[], i: number, monthly: boolean) => AxisLabel;
  /** Short date for segment titles ("5 груд." / "грудень 2026 р."). */
  short: (date: Date, monthly: boolean) => string;
  /** Readout title and live line ("Субота, 5 грудня" / "Грудень 2026 р."). */
  full: (date: Date, monthly: boolean) => string;
}

type Formats = Record<
  "day" | "dayYear" | "weekday" | "month" | "monthYear" | "monthLong" | "weekdayLong" | "dayMonthLong",
  Intl.DateTimeFormat
>;

function formats(locale: string): Formats {
  const fmt = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, o);
  return {
    day: fmt({ day: "numeric", month: "short" }),
    dayYear: fmt({ day: "numeric", month: "short", year: "numeric" }),
    weekday: fmt({ weekday: "short" }),
    month: fmt({ month: "short" }),
    monthYear: fmt({ month: "short", year: "numeric" }),
    monthLong: fmt({ month: "long", year: "numeric" }),
    // Standalone weekday: the combined uk format puts it in the accusative ("Неділю", final P2-5).
    weekdayLong: fmt({ weekday: "long" }),
    dayMonthLong: fmt({ day: "numeric", month: "long" }),
  };
}

/**
 * The year appears only when the range spans two years. Monthly: the first bucket and January. Daily: the first
 * labelled bucket (30d never draws bucket 0) and a bucket dated 1 January (final P2-4).
 */
function needsYear(buckets: ChartBucket[], i: number, monthly: boolean): boolean {
  const first = buckets[0]?.date.getFullYear();
  const last = buckets.at(-1)?.date.getFullYear();
  const date = buckets[i]?.date;
  if (first === last || !date) return false;
  if (monthly) return i === 0 || date.getMonth() === 0;
  const firstLabelled = buckets.findIndex((_, j) => isLabelled(j, buckets.length, false));
  return i === firstLabelled || (date.getMonth() === 0 && date.getDate() === 1);
}

interface AxisContext {
  f: Formats;
  todayText: string;
}

function axisLabel(
  { f, todayText }: AxisContext,
  buckets: ChartBucket[],
  i: number,
  monthly: boolean,
): AxisLabel {
  const date = buckets[i]?.date ?? new Date();
  const withYear = needsYear(buckets, i, monthly);
  if (monthly) return { line1: (withYear ? f.monthYear : f.month).format(date), line2: null, today: false };
  const today = i === buckets.length - 1;
  const line1 = (withYear ? f.dayYear : f.day).format(date);
  if (buckets.length > WEEK) return { line1, line2: null, today };
  return { line1, line2: today ? todayText : f.weekday.format(date), today };
}

function capitalise(text: string, locale: string): string {
  return text.charAt(0).toLocaleUpperCase(locale) + text.slice(1);
}

/** "Неділя, 6 грудня" / "Sunday, December 6"; monthly "Грудень 2026 р.". */
function fullDate(f: Formats, locale: string, date: Date, monthly: boolean): string {
  const text = monthly
    ? f.monthLong.format(date)
    : `${f.weekdayLong.format(date)}, ${f.dayMonthLong.format(date)}`;
  return capitalise(text, locale);
}

/** Intl formatters of the UI language, built once per language (DESIGN-4 decision 4). */
export function useDateLabels(): DateLabels {
  const { lang, t } = useT();
  return useMemo(() => {
    const locale = localeOf(lang);
    const f = formats(locale);
    const ctx = { f, todayText: t("stats.today") };
    return {
      axis: (buckets, i, monthly) => axisLabel(ctx, buckets, i, monthly),
      short: (date, monthly) => (monthly ? f.monthLong : f.day).format(date),
      full: (date, monthly) => fullDate(f, locale, date, monthly),
    };
  }, [lang, t]);
}
