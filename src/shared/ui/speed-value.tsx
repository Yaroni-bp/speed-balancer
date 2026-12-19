import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { bytesParts, speedParts } from "@/shared/lib/format";

/** "1,2 ГБ": tabular number + muted unit (DESIGN §2.2), for byte totals in tables. */
export function BytesValue({ bytes }: { bytes: number }) {
  const { lang } = useT();
  const { value, unit } = bytesParts(bytes, lang);
  return (
    <span className="tabular whitespace-nowrap">
      {value} <span className="text-text-2">{unit}</span>
    </span>
  );
}

/** "18,4 МБ/с": bold tabular number + muted regular unit (DESIGN §2.2). */
export function SpeedValue({ bps, className }: { bps: number; className?: string }) {
  const { lang } = useT();
  const { value, unit } = speedParts(bps, lang);
  return (
    <span className={cn("tabular whitespace-nowrap", className)}>
      <b className="font-semibold">{value}</b> <span className="font-normal text-text-2">{unit}</span>
    </span>
  );
}
