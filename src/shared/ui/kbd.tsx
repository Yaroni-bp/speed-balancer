import type { ReactNode } from "react";
import { cn } from "@/shared/lib/cn";

// DESIGN §3 Kbd: the fill depends on what the chip sits on.
const KBD_FILL = {
  onAccent: "bg-accent-active text-accent-ink",
  neutral: "bg-kbd text-text-2 shadow-[inset_0_0_0_1px_var(--sb-line)]",
  tip: "bg-kbd-tip text-tip-text",
} as const;

/** Keyboard shortcut chip ("Ctrl+V"); hidden from AT because the control carries `aria-keyshortcuts`. */
export function Kbd({
  on = "neutral",
  className,
  children,
}: {
  on?: keyof typeof KBD_FILL;
  className?: string;
  children: ReactNode;
}) {
  return (
    <kbd
      aria-hidden
      className={cn(
        "tabular inline-flex h-[18px] items-center whitespace-nowrap rounded-xs px-[5px] font-[550] font-sans text-2xs leading-none",
        KBD_FILL[on],
        className,
      )}
    >
      {children}
    </kbd>
  );
}
