import { Clock } from "lucide-react";
import { type KeyboardEvent, useId, useState } from "react";
import { cn } from "@/shared/lib/cn";
import { InputBox, inputClass } from "@/shared/ui/field";
import { hhmm, parseTime } from "./model";

interface TimeFieldProps {
  label: string;
  value: number;
  invalid: boolean;
  /** Id of the inline error the field shares with its pair. */
  errorId: string;
  onCommit: (min: number) => void;
}

/**
 * 24 h time as text (not `type="time"`, which follows the OS locale and may show AM/PM).
 * Commits on blur or Enter; text that isn't a time goes back to the last value.
 */
export function TimeField({ label, value, invalid, errorId, onCommit }: TimeFieldProps) {
  const id = useId();
  const [text, setText] = useState<string | null>(null);
  const commit = () => {
    if (text === null) return;
    const min = parseTime(text);
    setText(null);
    if (min !== null && min !== value) onCommit(min);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") commit();
  };
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <label htmlFor={id} className="font-medium text-sm text-text-2">
        {label}
      </label>
      <InputBox icon={Clock}>
        <input
          id={id}
          inputMode="numeric"
          maxLength={5}
          value={text ?? hhmm(value)}
          onChange={(e) => setText(e.target.value)}
          onBlur={commit}
          onKeyDown={onKeyDown}
          aria-invalid={invalid || undefined}
          aria-describedby={invalid ? errorId : undefined}
          className={cn("tabular", inputClass(invalid, "h-[34px]"))}
        />
      </InputBox>
    </div>
  );
}
