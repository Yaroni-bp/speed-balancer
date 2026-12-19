import type { AppError } from "@contracts";
import { Database, LoaderCircle, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { useT } from "@/shared/i18n";
import { statsClear, toAppError } from "@/shared/ipc";
import { Button } from "@/shared/ui/button";
import { ErrorNote } from "@/shared/ui/field";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalDescription, ModalFooter } from "@/shared/ui/modal";

/** One `stats_clear` at a time; the page empties only after the core confirms. */
function useClearCommand(onCleared: () => void) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const confirm = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await statsClear();
      onCleared();
    } catch (err) {
      setError(toAppError(err));
      setBusy(false);
    }
  };
  return { busy, error, confirm };
}

interface ClearStatsDialogProps {
  onClose: () => void;
  onCleared: () => void;
}

/**
 * FR-067 confirm (DESIGN-4 decision 8): alert modal, focus starts on Cancel, Enter never confirms, Esc closes and
 * focus returns to the opener. A failure keeps the dialog open with the reason; the shown data stays.
 */
export function ClearStatsDialog({ onClose, onCleared }: ClearStatsDialogProps) {
  const { t, errorText } = useT();
  const safe = useRef<HTMLButtonElement>(null);
  const { busy, error, confirm } = useClearCommand(onCleared);
  return (
    <Modal
      open
      alert
      described
      title={t("stats.clear.title")}
      locked={busy}
      initialFocus={safe}
      onClose={onClose}
    >
      <ModalBody>
        <ModalDescription>{t("stats.clear.body")}</ModalDescription>
        <p className="m-0 flex items-start gap-2 rounded-sm bg-hover px-2.5 py-2 text-[12.5px] leading-[1.45]">
          <Database {...ICON} className="mt-0.5 size-3.5 shrink-0 text-text-2" />
          {t("stats.clear.caps")}
        </p>
        {error ? (
          <div role="alert">
            <ErrorNote>{`${errorText(error)} ${t("stats.clear.kept")}`}</ErrorNote>
          </div>
        ) : null}
      </ModalBody>
      <ModalFooter>
        <Button ref={safe} variant="ghost" disabled={busy} onClick={onClose}>
          {t("dialog.cancel")}
        </Button>
        <Button variant="danger" disabled={busy} aria-busy={busy} onClick={() => void confirm()}>
          {busy ? <LoaderCircle {...ICON} className="spin" /> : <Trash2 {...ICON} />}
          {t(busy ? "stats.clear.busy" : "stats.clear.confirm")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
