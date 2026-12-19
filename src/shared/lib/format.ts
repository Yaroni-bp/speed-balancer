import { type Language, localeOf, type MessageKey, translate } from "@/shared/i18n";

/** Number and unit kept apart so the unit can be rendered muted (DESIGN §2.2). */
interface Quantity {
  value: string;
  unit: string;
}

// The 1024 base of every size, speed, cap and limit on screen (Windows convention, T059 units decision).
export const KIB = 1024;
export const MIB = KIB * 1024;
export const GIB = MIB * 1024;
const NBSP = " ";
const SEC_PER_MIN = 60;
const SEC_PER_HOUR = 3600;

const numberFormats = new Map<string, Intl.NumberFormat>();

/** One cached Intl.NumberFormat per language and options (numbers are formatted on every live tick). */
export function numberFormat(lang: Language, options: Intl.NumberFormatOptions): Intl.NumberFormat {
  const id = `${lang}:${JSON.stringify(options)}`;
  let nf = numberFormats.get(id);
  if (!nf) {
    nf = new Intl.NumberFormat(localeOf(lang), options);
    numberFormats.set(id, nf);
  }
  return nf;
}

function formatNumber(value: number, lang: Language, decimals: number): string {
  return numberFormat(lang, { minimumFractionDigits: decimals, maximumFractionDigits: decimals }).format(
    value,
  );
}

function quantity(
  value: number,
  divisor: number,
  decimals: number,
  unit: MessageKey,
  lang: Language,
): Quantity {
  return { value: formatNumber(value / divisor, lang, decimals), unit: translate(lang, unit) };
}

interface ByteUnit {
  divisor: number;
  decimals: number;
  unit: MessageKey;
}

function byteUnit(bytes: number): ByteUnit {
  if (bytes >= GIB) return { divisor: GIB, decimals: 1, unit: "unit.GB" };
  if (bytes >= MIB) return { divisor: MIB, decimals: 1, unit: "unit.MB" };
  if (bytes >= KIB) return { divisor: KIB, decimals: 0, unit: "unit.KB" };
  return { divisor: 1, decimals: 0, unit: "unit.B" };
}

export function bytesParts(bytes: number, lang: Language): Quantity {
  const { divisor, decimals, unit } = byteUnit(bytes);
  return quantity(bytes, divisor, decimals, unit, lang);
}

/** `bytes` as a bare number in the unit `reference` is shown in ("3,6" of "6,1 ГБ"). */
export function bytesValueIn(bytes: number, reference: number, lang: Language): string {
  const { divisor, decimals } = byteUnit(reference);
  return formatNumber(bytes / divisor, lang, decimals);
}

/** Speeds: KB/s below 1 MB/s, otherwise MB/s with one decimal; idle reads "0 MB/s". */
export function speedParts(bps: number, lang: Language): Quantity {
  if (bps <= 0) return quantity(0, 1, 0, "unit.MBps", lang);
  if (bps < MIB) return quantity(bps, KIB, 0, "unit.KBps", lang);
  return quantity(bps, MIB, 1, "unit.MBps", lang);
}

const join = (q: Quantity) => `${q.value}${NBSP}${q.unit}`;

export const formatBytes = (bytes: number, lang: Language): string => join(bytesParts(bytes, lang));

/** Remaining time: "< 1 хв", "12 хв", "1 год 5 хв". */
export function formatEta(seconds: number, lang: Language): string {
  if (seconds < SEC_PER_MIN) return translate(lang, "time.lessMin");
  if (seconds < SEC_PER_HOUR) return translate(lang, "time.min", { n: Math.ceil(seconds / SEC_PER_MIN) });
  const h = Math.floor(seconds / SEC_PER_HOUR);
  const m = Math.floor((seconds % SEC_PER_HOUR) / SEC_PER_MIN);
  return translate(lang, "time.hm", { h, m });
}
