import type { AppError, DownloadSummary } from "@contracts";
import { File, LoaderCircle, Magnet, Trash2 } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { useT } from "@/shared/i18n";
import { toAppError } from "@/shared/ipc";
import { useDownloads } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalDescription, ModalFooter } from "@/shared/ui/modal";
import { type PartialResult, removeSplit, sendBulk } from "./model";

// The confirm names the first five, then "і ще N" (DES-2 bulk confirm).
const NAME_LIMIT = 5;

export interface BulkRemoveRequest {
  /** Snapshot of the selection when the confirm opened. */
  items: DownloadSummary[];
  /** Gets focus back when the dialog closes (the select-all box: the bar itself may be gone). */
  returnTo: HTMLElement | null;
}

function NameList({ items }: { items: readonly DownloadSummary[] }) {
  const { t } = useT();
  const more = items.length - NAME_LIMIT;
  return (
    <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
      {items.slice(0, NAME_LIMIT).map((d) => {
        const Kind = d.kind === "torrent" ? Magnet : File;
        return (
          <li key={d.id} className="flex min-w-0 items-center gap-2 text-[13.5px]">
            <Kind {...ICON} className="size-4 shrink-0 text-text-2" />
            <span title={d.name} className="min-w-0 truncate">
              {d.name}
            </span>
          </li>
        );
      })}
      {more > 0 ? <li className="pl-6 text-sm text-text-2">{t("remove.bulk.more", { n: more })}</li> : null}
    </ul>
  );
}

/** Items of the request still in the list: `download:removed` per item drives "Видаляємо… N з M". */
function useRemovedCount(items: readonly DownloadSummary[]): number {
  const downloads = useDownloads();
  const ids = useMemo(() => new Set(items.map((d) => d.id)), [items]);
  return useMemo(() => items.length - downloads.filter((d) => ids.has(d.id)).length, [downloads, ids, items]);
}

/** One `download_bulk {remove}` at a time; errors stay inside the dialog and unlock it for another try. */
function useBulkRemove(items: readonly DownloadSummary[], onDone: (partial: PartialResult | null) => void) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const confirm = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      onDone(
        await sendBulk(
          "remove",
          items.map((d) => d.id),
        ),
      );
    } catch (err) {
      setError(toAppError(err));
      setBusy(false);
    }
  };
  return { busy, error, confirm };
}

interface ContentProps {
  request: BulkRemoveRequest;
  onClose: () => void;
  onDone: (partial: PartialResult | null) => void;
}

function ConfirmContent({ request, onClose, onDone }: ContentProps) {
  const { t, errorText } = useT();
  const { items, returnTo } = request;
  const total = items.length;
  const { busy, error, confirm } = useBulkRemove(items, onDone);
  const removed = useRemovedCount(items);
  const safe = useRef<HTMLButtonElement>(null);
  return (
    <Modal
      open
      alert
      title={t("remove.bulk.title", { n: total })}
      locked={busy}
      initialFocus={safe}
      returnTo={returnTo}
      described
      onClose={onClose}
    >
      <ModalBody>
        <NameList items={items} />
        <ModalDescription>{t("remove.bulk.body")}</ModalDescription>
        <p className="tabular m-0 text-sm text-text-2">{t("remove.bulk.split", removeSplit(items))}</p>
        {error ? (
          <p role="alert" className="m-0 text-err-text text-sm">
            {errorText(error)}
          </p>
        ) : null}
      </ModalBody>
      <ModalFooter>
        <Button ref={safe} variant="ghost" disabled={busy} onClick={onClose}>
          {t("dialog.cancel")}
        </Button>
        <Button variant="danger" disabled={busy} aria-busy={busy} onClick={() => void confirm()}>
          {busy ? <LoaderCircle {...ICON} className="spin" /> : <Trash2 {...ICON} />}
          <span className="tabular">
            {busy ? t("bulk.working", { done: removed, total }) : t("remove.bulk.confirm", { n: total })}
          </span>
        </Button>
      </ModalFooter>
    </Modal>
  );
}

/**
 * Bulk remove confirm (DESIGN §3, SPEC P2-3): names the count and the split, no "delete files" checkbox —
 * the core cancels active items (partial files deleted) and keeps finished files. Focus starts on Скасувати.
 */
export function BulkRemoveDialog({
  request,
  ...rest
}: Omit<ContentProps, "request"> & { request: BulkRemoveRequest | null }) {
  return request ? <ConfirmContent request={request} {...rest} /> : null;
}
