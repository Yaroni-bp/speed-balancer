import type { SettingsUpdateReq } from "@contracts";
import { Minus, Plus } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useState } from "react";
import { useT } from "@/shared/i18n";
import { cn } from "@/shared/lib/cn";
import { Button } from "@/shared/ui/button";
import { fieldBorder } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { SimpleTooltip } from "@/shared/ui/tooltip";
import { type RowIds, SettingRow } from "./SettingRow";
import { useSaveSetting } from "./use-save-setting";

interface Bounds {
  min: number;
  max: number;
}

/** A whole number within the bounds, or null (out-of-range values are never sent). */
function parseWithin(text: string, { min, max }: Bounds): number | null {
  if (!/^\s*\d{1,2}\s*$/.test(text)) return null;
  const n = Number(text);
  return n >= min && n <= max ? n : null;
}

interface StepperProps extends Bounds {
  ids: RowIds;
  value: number;
  draft: string | null;
  invalid: boolean;
  pending: boolean;
  onDraft: (text: string | null) => void;
  onCommit: () => void;
  onStep: (delta: number) => void;
}

/** Stepper (DESIGN §3): − / value / +; a bound reached disables that button. */
function Stepper(props: StepperProps) {
  const { ids, value, min, max, draft, invalid, pending, onDraft, onCommit, onStep } = props;
  const { t } = useT();
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") onCommit();
    if (e.key === "Escape") onDraft(null);
  };
  return (
    <div className={cn("flex h-[34px] items-center rounded-sm border bg-input", fieldBorder(invalid))}>
      <StepButton
        label={t("settings.maxActive.less")}
        disabled={pending || value <= min}
        onClick={() => onStep(-1)}
      >
        <Minus {...ICON} />
      </StepButton>
      <input
        inputMode="numeric"
        value={draft ?? String(value)}
        onChange={(e) => onDraft(e.target.value)}
        onBlur={onCommit}
        onKeyDown={onKeyDown}
        disabled={pending}
        aria-labelledby={ids.labelId}
        aria-describedby={`${ids.helpId} ${ids.errorId}`}
        aria-invalid={invalid || undefined}
        className="tabular h-full w-10 border-0 bg-transparent text-center font-medium text-text disabled:opacity-45"
      />
      <StepButton
        label={t("settings.maxActive.more")}
        disabled={pending || value >= max}
        onClick={() => onStep(1)}
      >
        <Plus {...ICON} />
      </StepButton>
    </div>
  );
}

interface NumberRowProps extends Bounds {
  label: string;
  help: string;
  /** Shown while the typed value is out of range. */
  rangeText: string;
  value: number;
  toPatch: (value: number) => SettingsUpdateReq;
}

/** Whole-number setting (up to two digits): typing commits on Enter or blur; out of range is not saved. */
export function NumberRow({ label, help, rangeText, value, min, max, toPatch }: NumberRowProps) {
  const { errorText } = useT();
  const { save, pending, saved, error } = useSaveSetting();
  // Only the text being typed is local; null = show the saved value.
  const [draft, setDraft] = useState<string | null>(null);
  const parsed = draft === null ? null : parseWithin(draft, { min, max });
  const invalid = draft !== null && parsed === null;

  const commit = () => {
    if (invalid) return;
    setDraft(null);
    if (parsed !== null && parsed !== value) void save(toPatch(parsed));
  };
  const step = (delta: number) => {
    setDraft(null);
    void save(toPatch(value + delta));
  };

  const saveError = error ? errorText(error) : null;
  return (
    <SettingRow label={label} help={help} saved={saved} error={invalid ? rangeText : saveError}>
      {(ids) => (
        <Stepper
          {...{ ids, value, min, max, draft, invalid, pending }}
          onDraft={setDraft}
          onCommit={commit}
          onStep={step}
        />
      )}
    </SettingRow>
  );
}

function StepButton({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <SimpleTooltip content={label}>
      <Button
        variant="ghost"
        size="icon"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
        className="size-8"
      >
        {children}
      </Button>
    </SimpleTooltip>
  );
}
