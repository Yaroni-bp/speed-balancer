import { useT } from "@/shared/i18n";
import { Toast, ToastLine, ToastTitle, useToastTimer } from "@/shared/ui/toast";
import { dismissPartial, type PartialItem } from "./partial-store";

/** "Виконано для N з M" after a bulk action where some items failed (FR-033); the rows keep their error text. */
export function PartialToast({ item }: { item: PartialItem }) {
  const { t } = useT();
  const close = useToastTimer(item.id, dismissPartial);
  return (
    <Toast tone="err" onClose={close}>
      <ToastTitle className="tabular">{t("bulk.partial.title", { ...item.result })}</ToastTitle>
      <ToastLine>{t("bulk.partial.line")}</ToastLine>
    </Toast>
  );
}
