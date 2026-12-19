import { Check } from "lucide-react";
import type { ComponentProps } from "react";
import { cn } from "@/shared/lib/cn";

/** DESIGN §3 checkbox: native input, 18 px, radius 5; checked = `text` fill + `canvas` check (neutral, not ember). */
export function Checkbox({ className, ...props }: Omit<ComponentProps<"input">, "type">) {
  return (
    <span className={cn("relative grid size-[18px] shrink-0 place-items-center", className)}>
      <input
        type="checkbox"
        className="peer size-[18px] cursor-pointer appearance-none rounded-[5px] border border-line-strong bg-input transition-colors duration-100 checked:border-text checked:bg-text hover:border-text-3 disabled:cursor-wait disabled:opacity-45"
        {...props}
      />
      <Check
        aria-hidden
        className="pointer-events-none absolute size-3 text-canvas opacity-0 peer-checked:opacity-100"
        strokeWidth={2.4}
      />
    </span>
  );
}
