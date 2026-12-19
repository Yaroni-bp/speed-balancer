import { Info } from "lucide-react";
import { useT } from "@/shared/i18n";
import { isPreview } from "@/shared/ipc";

/** Permanent strip in the browser preview (no Tauri core); absent in the real app. */
export function PreviewBanner() {
  const { t } = useT();
  if (!isPreview()) return null;
  return (
    <div
      role="note"
      className="flex shrink-0 items-center gap-2 border-line border-b bg-info-soft px-3.5 py-1.5 text-info-text text-sm"
    >
      <Info aria-hidden className="size-3.5 shrink-0" strokeWidth={1.6} />
      <p className="m-0 truncate">
        <b className="font-semibold">{t("preview.banner.title")}</b> {t("preview.banner.body")}
      </p>
    </div>
  );
}
