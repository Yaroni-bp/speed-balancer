import type { KeyboardEvent } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { fieldBorder } from "@/shared/ui/field";
import type { LimitEditor } from "./use-limit-editor";

// DESIGN §3: popover field 160 × 34, Settings row field 112 × 30.
const SIZE = { md: "h-[34px] w-[160px]", sm: "h-[30px] w-[112px]" } as const;

interface SpeedLimitFieldProps {
  editor: LimitEditor;
  size: keyof typeof SIZE;
  id?: string;
  /** Used when no visible <label htmlFor> names the input (the Settings row). */
  ariaLabel?: string;
  describedBy: string;
}

/** MB/s number input with the muted "МБ/с" suffix; applies on Enter or blur, Esc goes back to the value in force. */
export function SpeedLimitField({ editor, size, id, ariaLabel, describedBy }: SpeedLimitFieldProps) {
  const { t } = useT();
  const disabled = !editor.enabled;
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") editor.commit();
    // No stopPropagation: in a popover the same Esc also closes it and returns focus to the opener.
    if (e.key === "Escape") editor.revert();
  };
  return (
    <div
      className={cn(
        "flex items-center gap-1.5 rounded-sm border bg-input pr-2.5",
        SIZE[size],
        fieldBorder(editor.invalid),
        disabled && "opacity-60",
      )}
    >
      <input
        id={id}
        inputMode="decimal"
        autoComplete="off"
        value={editor.text}
        disabled={disabled}
        onChange={(e) => editor.edit(e.target.value)}
        onBlur={editor.commit}
        onKeyDown={onKeyDown}
        aria-label={ariaLabel}
        aria-describedby={describedBy}
        aria-invalid={editor.invalid || undefined}
        className="tabular h-full w-full min-w-0 rounded-sm border-0 bg-transparent pl-2.5 text-right text-[13.5px] text-text disabled:cursor-not-allowed"
      />
      <span aria-hidden className="shrink-0 text-sm text-text-2">
        {t("unit.MBps")}
      </span>
    </div>
  );
}
