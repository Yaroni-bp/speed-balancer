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

// Contract `Settings.maxActiveDownloads`: 1..10.
const MIN_ACTIVE = 1;
const MAX_ACTIVE = 10;

/** A whole number within 1..10, or null (out-of-range values are never sent). */
function parseActive(text: string): number | null {
  if (!/^\s*\d{1,2}\s*$/.test(text)) return null;
  const n = Number(text);
  return n >= MIN_ACTIVE && n <= MAX_ACTIVE ? n : null;
}

interface StepperProps {
  ids: RowIds;
  value: number;
  draft: string | null;
  pending: boolean;
  onDraft: (text: string | null) => void;
  onCommit: () => void;
  onStep: (delta: number) => void;
}

/** Stepper 1–10 (DESIGN §3): − / value / +; a bound reached disables that button. */
function Stepper({ ids, value, draft, pending, onDraft, onCommit, onStep }: StepperProps) {
  const { t } = useT();
  const invalid = draft !== null && parseActive(draft) === null;
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") onCommit();
    if (e.key === "Escape") onDraft(null);
  };
  return (
    <div className={cn("flex h-[34px] items-center rounded-sm border bg-input", fieldBorder(invalid))}>
      <StepButton
        label={t("settings.maxActive.less")}
        disabled={pending || value <= MIN_ACTIVE}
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
        disabled={pending || value >= MAX_ACTIVE}
        onClick={() => onStep(1)}
      >
        <Plus {...ICON} />
      </StepButton>
    </div>
  );
}

/** Max active downloads: typing commits on Enter or blur; out of range shows the reason and is not saved. */
export function MaxActiveRow({ value }: { value: number }) {
  const { t, errorText } = useT();
  const { save, pending, saved, error } = useSaveSetting();
  // Only the text being typed is local; null = show the saved value.
  const [draft, setDraft] = useState<string | null>(null);
  const parsed = draft === null ? null : parseActive(draft);
  const invalid = draft !== null && parsed === null;

  const commit = () => {
    if (invalid) return;
    setDraft(null);
    if (parsed !== null && parsed !== value) void save({ maxActiveDownloads: parsed });
  };
  const step = (delta: number) => {
    setDraft(null);
    void save({ maxActiveDownloads: value + delta });
  };

  const rangeText = invalid ? t("settings.maxActive.range", { n: value }) : null;
  return (
    <SettingRow
      label={t("settings.maxActive")}
      help={t("settings.maxActive.help")}
      saved={saved}
      error={rangeText ?? (error ? errorText(error) : null)}
    >
      {(ids) => (
        <Stepper {...{ ids, value, draft, pending }} onDraft={setDraft} onCommit={commit} onStep={step} />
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
