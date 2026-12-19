import type { DownloadSummary } from "@contracts";
import { type LucideIcon, Pause, Play, Trash2 } from "lucide-react";
import { useState } from "react";
import { type MessageKey, useT } from "@/shared/i18n";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { eligible } from "./model";

interface StateButtonProps {
  icon: LucideIcon;
  label: MessageKey;
  /** Why it is off when no selected item can take the action. */
  reason: MessageKey;
  applies: boolean;
  busy: boolean;
  onRun: () => void;
}

/** Pause / Продовжити: `aria-disabled` keeps it focusable so the reason tooltip shows on hover and focus. */
function StateButton({ icon: Icon, label, reason, applies, busy, onRun }: StateButtonProps) {
  const { t } = useT();
  const [tip, setTip] = useState(false);
  const off = !applies || busy;
  // Always inside the tooltip, so the button isn't remounted (and focus kept) when `applies` flips.
  return (
    <Tooltip open={tip && !applies} onOpenChange={setTip}>
      <TooltipTrigger asChild>
        <Button
          size="sm"
          aria-disabled={off || undefined}
          aria-busy={busy || undefined}
          onClick={() => {
            if (!off) onRun();
          }}
          className="mb-2"
        >
          <Icon {...ICON} />
          {t(label)}
        </Button>
      </TooltipTrigger>
      <TooltipContent>{t(reason)}</TooltipContent>
    </Tooltip>
  );
}

interface BulkBarProps {
  items: readonly DownloadSummary[];
  /** A pause/resume call is in flight. */
  busy: boolean;
  onPause: () => void;
  onResume: () => void;
  onClear: () => void;
  onRemove: () => void;
}

/** Bulk bar (DESIGN §3, L14): "Обрано N" · Пауза · Продовжити · spacer · Зняти вибір · danger remove last. */
export function BulkBar({ items, busy, onPause, onResume, onClear, onRemove }: BulkBarProps) {
  const { t } = useT();
  return (
    <>
      <b aria-live="polite" className="tabular mb-2 whitespace-nowrap font-semibold text-[13.5px]">
        {t("bulk.selected", { n: items.length })}
      </b>
      <StateButton
        icon={Pause}
        label="bulk.pause"
        reason="bulk.pause.none"
        applies={eligible("pause", items).length > 0}
        busy={busy}
        onRun={onPause}
      />
      <StateButton
        icon={Play}
        label="bulk.resume"
        reason="bulk.resume.none"
        applies={eligible("resume", items).length > 0}
        busy={busy}
        onRun={onResume}
      />
      <span className="flex-1" />
      <Button variant="ghost" size="sm" onClick={onClear} className="mb-2">
        {t("bulk.clear")}
      </Button>
      <Button variant="danger" size="sm" disabled={busy} onClick={onRemove} className="mb-2">
        <Trash2 {...ICON} />
        {t("bulk.remove")}
      </Button>
    </>
  );
}
