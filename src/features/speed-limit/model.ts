import { ArrowDownToLine } from "lucide-react";
import { type Language, translate } from "@/shared/i18n";
import { MIB, numberFormat } from "@/shared/lib/format";

/** DESIGN sprite `i-limit` (arrow down to a line); T059's channel menu item uses the same icon. */
export const LimitIcon = ArrowDownToLine;

// MB = 1024² B, the base of every speed on screen (Windows convention), so "Ліміт 2 МБ/с" matches the 2,0 МБ/с total.
// Input 0.1–10 000 MB/s in steps of 0.1; the result is clamped into the contract range 100 000..=10^10 B/s.
const MIN_BPS = 100_000;
const MAX_BPS = 10_000_000_000;
const MIN_TENTHS = 1;
const MAX_TENTHS = 100_000;
const TENTHS_PER_MB = 10;

const tenthsToBytes = (tenths: number): number =>
  Math.min(MAX_BPS, Math.max(MIN_BPS, Math.round((tenths * MIB) / TENTHS_PER_MB)));

export type LimitErrorKind = "range" | "format" | "rangeOff";

type LimitParse = { ok: true; bytesPerSec: number } | { ok: false; kind: "range" | "format" };

/** What a save asks for: on with a value, or off (the caller keeps whatever value it must store). */
export type LimitChange = { enabled: true; bytesPerSec: number } | { enabled: false };

/**
 * Typed MB/s → bytes/s. Spaces (incl. uk-UA grouping U+00A0 / U+202F) are ignored, `,` and `.` are both the
 * decimal mark, at most one decimal. The range check runs on integer tenths; bytes are rounded to whole bytes.
 */
export function parseLimit(text: string): LimitParse {
  const plain = text.replace(/\s/g, "").replace(",", ".");
  if (plain === "") return { ok: false, kind: "range" };
  const match = /^(\d+)(?:\.(\d))?$/.exec(plain);
  if (!match) return { ok: false, kind: "format" };
  const tenths = Number(match[1]) * TENTHS_PER_MB + Number(match[2] ?? 0);
  if (tenths < MIN_TENTHS || tenths > MAX_TENTHS) return { ok: false, kind: "range" };
  return { ok: true, bytesPerSec: tenthsToBytes(tenths) };
}

function mbNumber(bytesPerSec: number, lang: Language, grouping: boolean): string {
  const nf = numberFormat(lang, { maximumFractionDigits: 1, useGrouping: grouping });
  return nf.format(Math.round((bytesPerSec * TENTHS_PER_MB) / MIB) / TENTHS_PER_MB);
}

/** The field's text: "2", "2,5", "10000" (no grouping, so an English "10,000" is never read back as 10.0). */
export const limitInputText = (bytesPerSec: number, lang: Language): string =>
  mbNumber(bytesPerSec, lang, false);

/** "2 МБ/с", "10 000 МБ/с" for labels and messages. */
export const formatLimit = (bytesPerSec: number, lang: Language): string =>
  `${mbNumber(bytesPerSec, lang, true)} ${translate(lang, "unit.MBps")}`;
