import type { DataCap } from "@contracts";
import { TriangleAlert } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { capDate, capUsage, formatCapBytes } from "./cap-model";

const FULL = 100;

// Row: 72 × 4 bar on `track`; popover usage block: 120 × 6 on `line-strong` (DESIGN §3 Channel row tags / Cap popover).
const SIZE = {
  row: { box: "mt-1 text-xs text-text-2", bar: "h-1 w-[72px] rounded-[2px] bg-track" },
  panel: { box: "text-[13px] text-text", bar: "h-1.5 w-[120px] rounded-[3px] bg-line-strong" },
} as const;

// Extends div props: as a tooltip trigger (asChild) it receives Radix's ref, handlers and data attributes.
interface LineProps extends Omit<ComponentProps<"div">, "children"> {
  size: keyof typeof SIZE;
  percent: number;
  warn: boolean;
  /** Accessible name of the usage meter; null = the bar is decorative (amount unknown). */
  meterLabel: string | null;
  /** Focusable so its tooltip opens from the keyboard. */
  focusable: boolean;
  children: ReactNode;
}

/** Bar + text that wraps (never truncates); `warn-text` with a triangle, never colour alone. */
function Line({ size, percent, warn, meterLabel, focusable, children, className, ...rest }: LineProps) {
  const fill = Math.min(percent, FULL);
  const meter = meterLabel
    ? {
        role: "meter",
        "aria-valuemin": 0,
        "aria-valuemax": FULL,
        "aria-valuenow": fill,
        "aria-label": meterLabel,
      }
    : { "aria-hidden": true };
  return (
    <div
      {...rest}
      tabIndex={focusable ? 0 : undefined}
      className={cn("flex min-w-0 items-center gap-2", SIZE[size].box, warn && "text-warn-text", className)}
    >
      <span {...meter} className={cn("shrink-0 overflow-hidden", SIZE[size].bar)}>
        <i
          className={cn("block h-full", warn ? "bg-warn-text" : "bg-text-2")}
          style={{ width: `${fill}%` }}
        />
      </span>
      <span className="tabular inline-flex min-w-0 items-start gap-1">
        {warn ? <TriangleAlert aria-hidden className="mt-0.5 size-3 shrink-0" strokeWidth={1.6} /> : null}
        <span className="whitespace-normal text-balance">{children}</span>
      </span>
    </div>
  );
}

/** Usage bar + "120 МБ з 200 МБ"; `warn-text` with a triangle from 90 % (never colour alone), reached text at the cap. */
export function CapLine({ cap, size }: { cap: DataCap; size: keyof typeof SIZE }) {
  const { t, lang } = useT();
  const { percent, tone } = capUsage(cap);
  const used = formatCapBytes(cap.usedBytes, lang);
  const total = formatCapBytes(cap.capBytes, lang);
  const date = capDate(cap.resetsAt, lang);
  const near = tone === "near";
  const line = (
    <Line
      size={size}
      percent={percent}
      warn={tone !== "normal"}
      meterLabel={t("cap.bar.aria", { used, cap: total })}
      focusable={near}
    >
      {tone === "reached" ? t("cap.reached", { date }) : t("cap.used", { used, cap: total })}
      {near ? ` · ${t("dl.percent", { p: percent })}` : null}
    </Line>
  );
  if (!near) return line;
  return <SimpleTooltip content={t("cap.near.tip", { p: percent, cap: total, date })}>{line}</SimpleTooltip>;
}

/** Unreadable cap (D32) in the same style as "cap reached": the engine counts it as used up, so the bar is full. */
export function CapUnreadableLine() {
  const { t } = useT();
  return (
    <SimpleTooltip content={t("cap.unreadable.tip")}>
      <Line size="row" percent={FULL} warn meterLabel={null} focusable>
        {t("cap.unreadable")}
      </Line>
    </SimpleTooltip>
  );
}
