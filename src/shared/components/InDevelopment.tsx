import { type ComponentProps, type MouseEvent, type ReactElement, useState } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";

/** The shared "В розробці" / "In development" pill (DESIGN §3): dashed soon-line, never status colours. */
export function LaterBadge({ className }: { className?: string }) {
  const { t } = useT();
  return (
    <span
      className={cn(
        "inline-flex h-5 shrink-0 items-center whitespace-nowrap rounded-full border border-soon-line border-dashed px-[7px] font-semibold text-2xs text-soon-text",
        className,
      )}
    >
      {t("later.badge")}
    </span>
  );
}

/** Compact Later mark (DESIGN §3): solid 5 px dot where the pill doesn't fit; sr-only text keeps the meaning. */
export function LaterDot({ className }: { className?: string }) {
  const { t } = useT();
  return (
    <span className={cn("shrink-0", className)}>
      <span aria-hidden className="block size-[5px] rounded-full bg-soon-text" />
      <span className="sr-only">{t("later.badge")}</span>
    </span>
  );
}

interface InDevelopmentProps {
  /** One line of what the feature will do (SPEC §16, `later.Lxx.tip`). */
  tooltip: string;
  /** Prepended to the tooltip where the item's own label is hidden or may truncate (rail, narrow sidebar). */
  label?: string;
  side?: ComponentProps<typeof TooltipContent>["side"];
  /** The real entry point in its final place: a nav row, button, menu item or settings row (with a LaterBadge). */
  children: ReactElement;
}

/**
 * Later item: the wrapped control is aria-disabled, stays focusable and does nothing on click or Enter/Space
 * except show its tooltip (hover and keyboard focus show it too).
 */
export function InDevelopment({ tooltip, label, side, children }: InDevelopmentProps) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const text = t("later.tipPrefix", { text: tooltip });
  // Prevents the default activation and Radix's close-on-click, so the explanation stays visible.
  const showOnly = (e: MouseEvent) => {
    e.preventDefault();
    setOpen(true);
  };
  return (
    <Tooltip open={open} onOpenChange={setOpen}>
      <TooltipTrigger asChild aria-disabled="true" tabIndex={0} onClick={showOnly} onPointerDown={showOnly}>
        {children}
      </TooltipTrigger>
      <TooltipContent side={side}>{label ? `${label} · ${text}` : text}</TooltipContent>
    </Tooltip>
  );
}

/** DESIGN.md name for the same wrapper. */
export const LaterItem = InDevelopment;
