import { useEffect, useId, useRef } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { ErrorNote, Field, fieldBorder, Help } from "@/shared/ui/field";
import type { MirrorsState } from "./mirrors";

const ROWS = 3;

/** Optional mirrors, one per line; lines never wrap, so "Рядок 3" is the third line on screen. */
export function MirrorsField({ mirrors, disabled }: { mirrors: MirrorsState; disabled: boolean }) {
  const { t } = useT();
  const id = useId();
  const errorId = `${id}-error`;
  const helpId = `${id}-help`;
  const { text, reject, max, onChange } = mirrors;
  const invalid = reject !== null;
  const input = useRef<HTMLTextAreaElement>(null);
  const notes = useRef<HTMLDivElement>(null);
  // The field can be scrolled out of the dialog when Start is refused: bring the reason and the caret into view.
  useEffect(() => {
    if (!invalid) return;
    input.current?.focus();
    notes.current?.scrollIntoView({ block: "nearest" });
  }, [invalid]);
  return (
    <Field label={t("add.mirrors.label")} htmlFor={id}>
      <textarea
        ref={input}
        id={id}
        name="mirrors"
        rows={ROWS}
        wrap="off"
        inputMode="url"
        spellCheck={false}
        autoComplete="off"
        value={text}
        disabled={disabled}
        aria-invalid={invalid || undefined}
        aria-describedby={reject ? `${errorId} ${helpId}` : helpId}
        onChange={(e) => onChange(e.target.value)}
        className={cn(
          "block w-full min-w-0 shrink-0 resize-y rounded-sm border bg-input px-3 py-2 text-[13.5px] text-text leading-5 disabled:opacity-60",
          fieldBorder(invalid),
        )}
      />
      <div ref={notes} aria-live="polite" className="flex flex-col gap-1.5">
        {reject ? <ErrorNote id={errorId}>{t(reject.key, reject.params)}</ErrorNote> : null}
        <Help id={helpId}>{t("add.mirrors.helper", { max })}</Help>
      </div>
    </Field>
  );
}
