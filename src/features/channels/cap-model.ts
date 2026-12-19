import type { Channel, DataCap } from "@contracts";
import { type Language, localeOf, translate } from "@/shared/i18n";
import { GIB, MIB, numberFormat } from "@/shared/lib/format";

export type CapUnit = "MB" | "GB";

// Same 1024 base as every other size on screen (T059 units decision), so "200 МБ" of a cap reads as 200 МБ of usage.
const CAP_UNIT_BYTES: Record<CapUnit, number> = { MB: MIB, GB: GIB };

// Input 10 MB–100 000 GB; the result is clamped into the contract range 10^7..=10^14 B.
const MIN_INPUT_BYTES = 10 * MIB;
const MAX_INPUT_BYTES = 100_000 * GIB;
const MIN_CAP_BYTES = 10_000_000;
const MAX_CAP_BYTES = 100_000_000_000_000;
const HUNDREDTHS = 100;
const MIN_DAY = 1;
const MAX_DAY = 31;
const NEAR_PERCENT = 90;
const FULL_PERCENT = 100;
export const DEFAULT_RESET_DAY = 1;

/** Typed amount in `unit` → bytes, or null when it is not a number with at most two decimals inside the range. */
export function parseCapAmount(text: string, unit: CapUnit): number | null {
  const match = /^(\d+)(?:\.(\d{1,2}))?$/.exec(text.replace(/\s/g, "").replace(",", "."));
  if (!match) return null;
  const hundredths = Number(match[1]) * HUNDREDTHS + Number((match[2] ?? "").padEnd(2, "0"));
  const bytes = Math.round((hundredths * CAP_UNIT_BYTES[unit]) / HUNDREDTHS);
  if (bytes < MIN_INPUT_BYTES || bytes > MAX_INPUT_BYTES) return null;
  return Math.min(MAX_CAP_BYTES, Math.max(MIN_CAP_BYTES, bytes));
}

export function parseResetDay(text: string): number | null {
  if (!/^\d{1,2}$/.test(text.trim())) return null;
  const day = Number(text.trim());
  return day >= MIN_DAY && day <= MAX_DAY ? day : null;
}

/** The unit a stored cap is shown in: ГБ from 1 GB up. */
export const capUnitOf = (capBytes: number): CapUnit => (capBytes >= GIB ? "GB" : "MB");

const numberText = (value: number, lang: Language, digits: number, grouping: boolean): string =>
  numberFormat(lang, { maximumFractionDigits: digits, useGrouping: grouping }).format(value);

/** Field text of `capBytes` in `unit` ("200", "7,5"); no grouping, so it parses back. */
export const capAmountText = (capBytes: number, unit: CapUnit, lang: Language): string =>
  numberText(capBytes / CAP_UNIT_BYTES[unit], lang, 2, false);

/** "120 МБ", "7,4 ГБ" for usage and cap labels. */
export function formatCapBytes(bytes: number, lang: Language): string {
  const unit = capUnitOf(bytes);
  const value = numberText(bytes / CAP_UNIT_BYTES[unit], lang, 1, true);
  return `${value} ${translate(lang, unit === "GB" ? "unit.GB" : "unit.MB")}`;
}

const dateFormats = new Map<Language, Intl.DateTimeFormat>();

/** Local "1 січня" / "January 1" for reset and period dates. */
export function capDate(at: number, lang: Language): string {
  let df = dateFormats.get(lang);
  if (!df) {
    df = new Intl.DateTimeFormat(localeOf(lang), { day: "numeric", month: "long" });
    dateFormats.set(lang, df);
  }
  return df.format(new Date(at));
}

export type CapTone = "normal" | "near" | "reached";

interface CapUsage {
  /** Floored, so 89,6 % never reads as a neutral "90 %". */
  percent: number;
  tone: CapTone;
}

export function capUsage(cap: DataCap): CapUsage {
  const percent = Math.floor((cap.usedBytes / cap.capBytes) * FULL_PERCENT);
  if (cap.reached) return { percent: Math.max(percent, FULL_PERCENT), tone: "reached" };
  return { percent, tone: percent >= NEAR_PERCENT ? "near" : "normal" };
}

/** Earliest reset among selected channels at their cap (the day a data-cap wait ends by itself); null when none. */
export function earliestCapReset(channels: readonly Channel[]): number | null {
  let earliest: number | null = null;
  for (const c of channels) {
    if (!c.selected || !c.cap?.reached) continue;
    if (earliest === null || c.cap.resetsAt < earliest) earliest = c.cap.resetsAt;
  }
  return earliest;
}
