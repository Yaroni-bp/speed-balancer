import {
  CircleAlert,
  CircleCheck,
  CircleDot,
  LoaderCircle,
  type LucideIcon,
  TriangleAlert,
} from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/shared/lib/cn";
import { SimpleTooltip } from "@/shared/ui/tooltip";

export type BadgeTone = "ok" | "info" | "warn" | "err" | "neutral" | "ember";

const TONE_CLASS: Record<BadgeTone, string> = {
  ok: "bg-ok-soft text-ok-text",
  info: "bg-info-soft text-info-text",
  warn: "bg-warn-soft text-warn-text",
  err: "bg-err-soft text-err-text",
  neutral: "bg-neutral-soft text-text-2",
  ember: "border border-accent-line bg-accent-soft text-accent-text",
};

const ICON_PROPS = { "aria-hidden": true, className: "size-[13px] shrink-0", strokeWidth: 1.6 } as const;

// Never colour alone (DESIGN §1): ok check, info spinner, warn triangle, err circle, active session dot.
function ToneIcon({ tone }: { tone: BadgeTone }) {
  if (tone === "ok") return <CircleCheck {...ICON_PROPS} />;
  if (tone === "info") return <LoaderCircle {...ICON_PROPS} className={cn(ICON_PROPS.className, "spin")} />;
  if (tone === "warn") return <TriangleAlert {...ICON_PROPS} />;
  if (tone === "err") return <CircleAlert {...ICON_PROPS} />;
  if (tone === "ember") return <CircleDot {...ICON_PROPS} />;
  return null;
}

interface BadgeProps {
  tone: BadgeTone;
  children: ReactNode;
  /** Explanation + next step; makes the badge focusable so keyboard users get it too. */
  tip?: string;
  /** Tags (e.g. "Лімітний") carry no icon. */
  plain?: boolean;
  /** Replaces the tone icon where the word needs its own glyph (queued clock, paused, seeding upload). */
  icon?: LucideIcon;
  className?: string;
}

/** Status badge (DESIGN §3): 22 px, soft fill + `*-text`, icon 13 px + word. */
export function Badge({ tone, children, tip, plain, icon: Icon, className }: BadgeProps) {
  const badge = (
    <span
      tabIndex={tip ? 0 : undefined}
      className={cn(
        "inline-flex h-[22px] shrink-0 items-center gap-[5px] whitespace-nowrap rounded-sm px-2 font-medium text-xs",
        TONE_CLASS[tone],
        className,
      )}
    >
      {Icon ? <Icon {...ICON_PROPS} /> : null}
      {plain || Icon ? null : <ToneIcon tone={tone} />}
      {children}
    </span>
  );
  return tip ? <SimpleTooltip content={tip}>{badge}</SimpleTooltip> : badge;
}
