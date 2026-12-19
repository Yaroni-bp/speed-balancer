import type { DataCap } from "@contracts";
import { CircleCheck, Info, RotateCw, TriangleAlert } from "lucide-react";
import { type KeyboardEvent, useEffect, useId, useRef } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { ErrorNote, Field, fieldBorder, Help } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { SavedMark } from "@/shared/ui/saved-mark";
import { Segmented } from "@/shared/ui/segmented";
import { SettingSwitch } from "@/shared/ui/switch";
import { CapLine } from "./CapLine";
import { type CapUnit, capDate, formatCapBytes } from "./cap-model";
import type { CapEditor, CapReset } from "./use-cap-editor";

// DESIGN §3 Cap popover: amount field 120 px, reset day 72 px, 34 px high like the limit field.
const WIDTH = { amount: "w-[120px]", day: "w-[72px]" } as const;

interface NumberFieldProps {
  id: string;
  inputMode: "decimal" | "numeric";
  value: string;
  width: keyof typeof WIDTH;
  disabled: boolean;
  invalid: boolean;
  describedBy: string;
  onChange: (text: string) => void;
  onCommit: () => void;
}

/** Number input; applies on Enter or blur (Esc closes the popover and drops the draft). */
function NumberField({
  id,
  inputMode,
  value,
  width,
  disabled,
  invalid,
  describedBy,
  onChange,
  onCommit,
}: NumberFieldProps) {
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") onCommit();
  };
  return (
    <input
      id={id}
      inputMode={inputMode}
      autoComplete="off"
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
      onBlur={onCommit}
      onKeyDown={onKeyDown}
      aria-describedby={describedBy}
      aria-invalid={invalid || undefined}
      className={cn(
        "tabular h-[34px] rounded-sm border bg-input px-2.5 text-right text-[13.5px] text-text disabled:cursor-not-allowed disabled:opacity-60",
        WIDTH[width],
        fieldBorder(invalid),
      )}
    />
  );
}

function AmountRow({ editor }: { editor: CapEditor }) {
  const { t } = useT();
  const id = useId();
  const noteId = `${id}-n`;
  return (
    <div className="flex items-start gap-2.5">
      <div className="flex-1">
        <Field label={t("cap.amount")} htmlFor={id}>
          <NumberField
            id={id}
            width="amount"
            inputMode="decimal"
            value={editor.amount}
            disabled={!editor.enabled}
            invalid={editor.amountError !== null}
            describedBy={noteId}
            onChange={editor.editAmount}
            onCommit={editor.commit}
          />
          <div id={noteId} aria-live="polite">
            {editor.amountError ? (
              <ErrorNote>{editor.amountError}</ErrorNote>
            ) : (
              <Help>{t("cap.amount.range")}</Help>
            )}
          </div>
        </Field>
      </div>
      <div className="w-[104px] shrink-0 pt-px">
        <Segmented<CapUnit>
          size="sm"
          legend={<span className="sr-only">{t("unit.choose")}</span>}
          value={editor.unit}
          disabled={!editor.enabled || editor.pending}
          onChange={editor.setUnit}
          options={[
            { value: "MB", label: t("unit.MB") },
            { value: "GB", label: t("unit.GB") },
          ]}
        />
      </div>
    </div>
  );
}

function DayField({ editor }: { editor: CapEditor }) {
  const { t } = useT();
  const id = useId();
  const noteId = `${id}-n`;
  return (
    <Field label={t("cap.day")} htmlFor={id}>
      <NumberField
        id={id}
        width="day"
        inputMode="numeric"
        value={editor.day}
        disabled={!editor.enabled}
        invalid={editor.dayError !== null}
        describedBy={noteId}
        onChange={editor.editDay}
        onCommit={editor.commit}
      />
      <div id={noteId} aria-live="polite">
        {editor.dayError ? <ErrorNote>{editor.dayError}</ErrorNote> : <Help>{t("cap.day.help")}</Help>}
      </div>
    </Field>
  );
}

/** "Скинути зараз" swaps itself for the inline confirm; focus lands on "Ні" and Enter there does not reset. */
function ResetControl({ reset, question }: { reset: CapReset; question: string }) {
  const { t } = useT();
  const no = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (reset.confirming) no.current?.focus();
  }, [reset.confirming]);
  if (!reset.confirming) {
    return (
      <Button size="sm" disabled={reset.pending} aria-busy={reset.pending || undefined} onClick={reset.ask}>
        <RotateCw {...ICON} />
        {t("cap.reset")}
      </Button>
    );
  }
  return (
    // biome-ignore lint/a11y/useSemanticElements: a group of two buttons, not a form fieldset.
    <div role="group" aria-label={t("cap.reset")} className="flex flex-col gap-2">
      <p className="m-0 text-sm text-text">{question}</p>
      <div className="flex gap-2">
        <Button size="sm" onClick={reset.confirm}>
          {t("cap.reset.yes")}
        </Button>
        <Button ref={no} size="sm" variant="ghost" onClick={reset.cancel}>
          {t("cap.reset.no")}
        </Button>
      </div>
    </div>
  );
}

function OkLine({ text }: { text: string }) {
  return (
    <p className="m-0 flex items-center gap-1.5 text-ok-text text-sm">
      <CircleCheck {...ICON} className="size-3.5 shrink-0" />
      {text}
    </p>
  );
}

function UsageStatus({ editor, cap }: { editor: CapEditor; cap: DataCap }) {
  const { t } = useT();
  if (editor.reset.done) return <OkLine text={t("cap.reset.done")} />;
  if (editor.raised) return <OkLine text={t("cap.raised")} />;
  if (cap.reached) return <p className="m-0 text-sm text-text">{t("cap.reached.help")}</p>;
  return null;
}

/** Usage block on the `hover` tint (only while a cap is stored): bar, period, status line, "Скинути зараз". */
function UsageBlock({ editor, cap }: { editor: CapEditor; cap: DataCap }) {
  const { t, lang } = useT();
  const period = t("cap.period", {
    start: capDate(cap.periodStartAt, lang),
    reset: capDate(cap.resetsAt, lang),
  });
  return (
    <div className="flex flex-col items-start gap-2 rounded-md bg-hover p-3">
      <CapLine cap={cap} size="panel" />
      <p className="tabular m-0 text-sm text-text-2">{period}</p>
      <div aria-live="polite">
        <UsageStatus editor={editor} cap={cap} />
      </div>
      <ResetControl
        reset={editor.reset}
        question={t("cap.reset.confirm", { used: formatCapBytes(cap.usedBytes, lang) })}
      />
    </div>
  );
}

/** Unreadable cap (D32): warning instead of usage; "Скинути зараз" removes the cap, so its confirm says so. */
function InvalidBlock({ reset }: { reset: CapReset }) {
  const { t } = useT();
  return (
    <div className="flex flex-col items-start gap-2 rounded-md bg-hover p-3">
      <p className="m-0 flex items-start gap-1.5 text-sm text-warn-text">
        <TriangleAlert {...ICON} className="mt-0.5 size-3.5 shrink-0" />
        <span>{t("cap.unreadable")}</span>
      </p>
      <p className="m-0 text-sm text-text-2">{t("cap.unreadable.tip")}</p>
      <ResetControl reset={reset} question={t("cap.unreadable.reset.confirm")} />
    </div>
  );
}

interface CapPanelProps {
  editor: CapEditor;
  cap: DataCap | null;
  /** `Channel.capInvalid`: the stored cap couldn't be read (`cap` is then null). */
  invalid: boolean;
  titleId: string;
  sub: string;
}

/** Data-cap popover body (DESIGN §3, L04): same shell as the speed-limit popover. */
export function CapPanel({ editor, cap, invalid, titleId, sub }: CapPanelProps) {
  const { t } = useT();
  const base = useId();
  const ids = { labelId: titleId, helpId: `${base}-h`, errorId: `${base}-e` };
  return (
    <div className="flex flex-col gap-3" aria-busy={editor.pending || undefined}>
      <div className="flex items-start gap-2">
        <div className="flex min-w-0 flex-col">
          <b id={titleId} className="font-semibold text-[13.5px] text-text">
            {t("cap.title")}
          </b>
          <span title={sub} className="truncate text-sm text-text-2">
            {sub}
          </span>
        </div>
        <SavedMark show={editor.saved} />
        <span className="flex-1" />
        <SettingSwitch ids={ids} checked={editor.enabled} busy={editor.pending} onChange={editor.toggle} />
      </div>
      <p id={ids.helpId} className="m-0 text-sm text-text-2">
        {t("cap.help")}
      </p>
      <AmountRow editor={editor} />
      <DayField editor={editor} />
      {editor.enabled && cap ? <UsageBlock editor={editor} cap={cap} /> : null}
      {invalid ? <InvalidBlock reset={editor.reset} /> : null}
      <div id={ids.errorId} aria-live="polite">
        {editor.error ? <ErrorNote>{editor.error}</ErrorNote> : null}
      </div>
      <p className="m-0 flex items-start gap-1.5 border-line border-t pt-2.5 text-sm text-text-2">
        <Info {...ICON} className="mt-0.5 size-3.5 shrink-0" />
        <span>{t("cap.counted")}</span>
      </p>
    </div>
  );
}
