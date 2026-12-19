import { Check } from "lucide-react";
import { useT } from "@/shared/i18n";
import { ICON } from "./icon";

/** "Збережено" next to a label while `show` is on (DESIGN §3 settings row); the wrapper is the polite live region. */
export function SavedMark({ show, className }: { show: boolean; className?: string }) {
  const { t } = useT();
  return (
    <span aria-live="polite" className={className}>
      {show ? (
        <span className="inline-flex items-center gap-1 whitespace-nowrap font-medium text-ok-text text-sm">
          <Check {...ICON} className="size-[13px]" />
          {t("settings.saved")}
        </span>
      ) : null}
    </span>
  );
}
