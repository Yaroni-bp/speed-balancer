import type { ReactNode } from "react";
import { cn } from "@/shared/lib/cn";

export interface SegmentOption<V extends string> {
  value: V;
  label: string;
}

interface SegmentedProps<V extends string> {
  /** Visible field label (may hold an info button). */
  legend: ReactNode;
  options: SegmentOption<V>[];
  value: V;
  onChange: (value: V) => void;
  disabled?: boolean;
  size?: "md" | "sm";
  /** The legend stays for screen readers only (the dialog title already names the choice). */
  labelHidden?: boolean;
  /** Width and alignment of the whole control in its parent. */
  className?: string;
}

/** Segmented control (DESIGN §3): seg-track, sliding-look thumb, text only, labels may wrap at narrow widths. */
export function Segmented<V extends string>({
  legend,
  options,
  value,
  onChange,
  disabled,
  size = "md",
  labelHidden,
  className,
}: SegmentedProps<V>) {
  return (
    <fieldset className={cn("m-0 min-w-0 border-0 p-0", className)}>
      <legend
        className={cn(
          "flex items-center gap-1 p-0 font-medium text-sm text-text-2",
          labelHidden && "sr-only",
        )}
      >
        {legend}
      </legend>
      <div
        className={cn(
          "grid auto-cols-fr grid-flow-col gap-[3px] rounded-md border border-line bg-seg-track p-[3px]",
          !labelHidden && "mt-1.5",
        )}
      >
        {options.map((option) => {
          const pressed = option.value === value;
          return (
            <button
              key={option.value}
              type="button"
              aria-pressed={pressed}
              disabled={disabled}
              onClick={() => {
                if (!pressed) onChange(option.value);
              }}
              className={cn(
                "flex items-center justify-center rounded-[5px] px-1.5 text-center font-medium leading-[1.15] transition-colors duration-200 ease-out disabled:cursor-not-allowed disabled:opacity-45",
                size === "sm" ? "min-h-7 text-sm" : "min-h-[34px] text-[13px]",
                pressed
                  ? "bg-[var(--sb-seg-thumb)] text-text shadow-[var(--sb-seg-shadow)]"
                  : "text-text-2 hover:text-text",
              )}
            >
              {option.label}
            </button>
          );
        })}
      </div>
    </fieldset>
  );
}
