import { Minus } from "lucide-react";
import { useT } from "@/shared/i18n";
import { Checkbox } from "@/shared/ui/checkbox";

interface SelectAllBoxProps {
  id: string;
  /** Selected visible rows. */
  selected: number;
  /** Visible rows (current tab + search result). */
  total: number;
  onToggle: () => void;
}

/**
 * Select-all for the current tab + search (DESIGN §3 Checkbox, indeterminate): the native `indeterminate`
 * flag gives AT "mixed"; the minus mark and fill are drawn here because the shared Checkbox has no such state.
 */
export function SelectAllBox({ id, selected, total, onToggle }: SelectAllBoxProps) {
  const { t } = useT();
  const mixed = selected > 0 && selected < total;
  return (
    <span className="relative mb-2 grid size-[18px] shrink-0 place-items-center [&_input:indeterminate]:border-text [&_input:indeterminate]:bg-text">
      <Checkbox
        ref={(el) => {
          if (el) el.indeterminate = mixed;
        }}
        id={id}
        aria-label={t("bulk.selectAll")}
        checked={total > 0 && selected === total}
        disabled={total === 0}
        onChange={onToggle}
      />
      {mixed ? (
        <Minus aria-hidden className="pointer-events-none absolute size-3 text-canvas" strokeWidth={2.4} />
      ) : null}
    </span>
  );
}
