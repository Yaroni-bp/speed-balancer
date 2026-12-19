import { ArrowRight, Shield } from "lucide-react";
import { useState } from "react";
import { useT } from "@/shared/i18n";
import { ICON } from "@/shared/ui/icon";
import { ExclusionsDialog } from "./ExclusionsDialog";
import { useExclusions } from "./use-exclusions";

/** Session-panel row "Винятки для програм · N програм →" (both modes); owns the list the dialog edits. */
export function ExclusionsEntry() {
  const { t } = useT();
  const exclusions = useExclusions();
  const [open, setOpen] = useState(false);
  const { list } = exclusions;
  let count: string | null = null;
  if (list.status === "ready") {
    count = list.apps.length ? t("excl.row.count", { n: list.apps.length }) : t("excl.row.none");
  }
  return (
    <>
      <button
        type="button"
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
        className="flex w-full items-center gap-2 rounded-sm border border-line-strong px-2.5 py-[9px] text-left text-[13px] text-text transition-colors duration-150 hover:bg-hover"
      >
        <Shield {...ICON} className="size-4 shrink-0 text-text-2" />
        <span className="min-w-0 flex-1 truncate">{t("excl.title")}</span>
        {/* Below 1000 px the session column is narrow: the count goes screen-reader only so the label never truncates. */}
        {count ? (
          <span className="shrink-0 text-text-2 tabular-nums max-[999px]:sr-only">{count}</span>
        ) : null}
        <ArrowRight {...ICON} className="size-4 shrink-0 text-text-2" />
      </button>
      {/* Mounted only while open: the modal returns focus to this row, which had focus when it mounted. */}
      {open ? <ExclusionsDialog exclusions={exclusions} onClose={() => setOpen(false)} /> : null}
    </>
  );
}
