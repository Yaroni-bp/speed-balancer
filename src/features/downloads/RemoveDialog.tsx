import type { AppError, DownloadSummary } from "@contracts";
import { File, Magnet, Trash2, TriangleAlert } from "lucide-react";
import { useId, useRef, useState } from "react";
import { type Translator, useT } from "@/shared/i18n";
import { invoke, toAppError } from "@/shared/ipc";
import { bytesValueIn, formatBytes } from "@/shared/lib/format";
import { useAppStore } from "@/shared/store";
import { Button } from "@/shared/ui/button";
import { Checkbox } from "@/shared/ui/checkbox";
import { ICON } from "@/shared/ui/icon";
import { Modal, ModalBody, ModalDescription, ModalFooter } from "@/shared/ui/modal";
import { canDeleteFiles, isFinished, progressText } from "./model";

interface RemoveRequest {
  d: DownloadSummary;
  /** Gets focus back when the dialog closes (the row's ⋯ button). */
  returnTo: HTMLElement | null;
}

/** Remove/cancel confirm state for one list; `ask` is what row menus call. */
export function useRemoveConfirm() {
  const [request, setRequest] = useState<RemoveRequest | null>(null);
  return {
    request,
    ask: (d: DownloadSummary, returnTo: HTMLElement | null) => setRequest({ d, returnTo }),
    close: () => setRequest(null),
  };
}

interface Copy {
  title: string;
  body: string;
  keep: string;
  confirm: string;
  /** Under the unchecked box (cancel only): what stays on disk. */
  partial: string | null;
  /** Bytes that "Delete files" would remove. */
  size: string;
}

function copyFor(d: DownloadSummary, deleteFiles: boolean, { t, lang }: Translator): Copy {
  if (isFinished(d.state)) {
    return {
      title: t("remove.done.title"),
      body: t("remove.done.body", { folder: d.saveDir }),
      keep: t("remove.keepDone"),
      confirm: t(deleteFiles ? "remove.confirmDelete" : "remove.confirmRemove"),
      partial: null,
      size: formatBytes(d.sizeBytes ?? d.doneBytes, lang),
    };
  }
  const known = d.sizeBytes !== null;
  const total = known ? formatBytes(d.sizeBytes ?? 0, lang) : t("dl.sizeUnknown");
  const done = known ? bytesValueIn(d.doneBytes, d.sizeBytes ?? 0, lang) : formatBytes(d.doneBytes, lang);
  return {
    title: t("remove.cancel.title"),
    body: t("remove.cancel.body", { done, total }),
    keep: t("remove.keep"),
    confirm: t(deleteFiles ? "remove.confirmCancelDelete" : "remove.confirmCancel"),
    partial: t("remove.deleteFiles.partial"),
    size: formatBytes(d.doneBytes, lang),
  };
}

function FileBlock({ d }: { d: DownloadSummary }) {
  const { lang } = useT();
  const Kind = d.kind === "torrent" ? Magnet : File;
  return (
    <div className="flex min-w-0 items-center gap-3 rounded-md border border-line-strong px-3 py-2.5">
      <span className="grid size-8 shrink-0 place-items-center rounded-sm bg-hover-strong text-text-2">
        <Kind {...ICON} className="size-4" />
      </span>
      <div className="min-w-0">
        <div title={d.name} className="truncate font-medium">
          {d.name}
        </div>
        <div className="tabular text-sm text-text-2">{progressText(d.doneBytes, d.sizeBytes, lang)}</div>
      </div>
    </div>
  );
}

interface FieldProps {
  copy: Copy;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}

/** "Також видалити файли з диска", unchecked by default; when checked a warn line names the size. */
function DeleteFilesField({ copy, checked, disabled, onChange }: FieldProps) {
  const { t } = useT();
  const helpId = useId();
  const boxId = useId();
  const warn = checked ? t("remove.deleteFiles.warn", { size: copy.size }) : null;
  const help = warn ?? copy.partial;
  return (
    <div>
      <label htmlFor={boxId} className="inline-flex cursor-pointer items-center gap-2.5 text-[13.5px]">
        <Checkbox
          id={boxId}
          checked={checked}
          disabled={disabled}
          aria-describedby={help ? helpId : undefined}
          onChange={(e) => onChange(e.target.checked)}
        />
        {t("remove.deleteFiles")}
      </label>
      {warn ? (
        <p id={helpId} className="m-0 mt-1.5 ml-7 flex items-start gap-1.5 text-sm text-warn-text">
          <TriangleAlert {...ICON} className="mt-0.5 size-3.5 shrink-0" />
          {warn}
        </p>
      ) : null}
      {!warn && help ? (
        <p id={helpId} className="m-0 mt-1 ml-7 text-sm text-text-2">
          {help}
        </p>
      ) : null}
    </div>
  );
}

/** One `download_remove` at a time; the row leaves the list only after the core confirms. */
function useRemoveCommand(d: DownloadSummary, onDone: () => void) {
  const removeDownload = useAppStore((s) => s.removeDownload);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const confirm = async (deleteFiles: boolean) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await invoke("download_remove", { id: d.id, deleteFiles });
      removeDownload(d.id);
      onDone();
    } catch (err) {
      setError(toAppError(err));
      setBusy(false);
    }
  };
  return { busy, error, confirm };
}

function ConfirmContent({ request, onClose }: { request: RemoveRequest; onClose: () => void }) {
  const tr = useT();
  const { d, returnTo } = request;
  const [wantsDelete, setWantsDelete] = useState(false);
  const offerDelete = canDeleteFiles(d.state);
  const deleteFiles = offerDelete && wantsDelete;
  const { busy, error, confirm } = useRemoveCommand(d, onClose);
  const safe = useRef<HTMLButtonElement>(null);
  const copy = copyFor(d, deleteFiles, tr);
  return (
    <Modal
      open
      alert
      title={copy.title}
      locked={busy}
      initialFocus={safe}
      returnTo={returnTo}
      described
      onClose={onClose}
    >
      <ModalBody>
        <FileBlock d={d} />
        <ModalDescription>{copy.body}</ModalDescription>
        {offerDelete ? (
          <DeleteFilesField copy={copy} checked={deleteFiles} disabled={busy} onChange={setWantsDelete} />
        ) : null}
        {error ? (
          <p role="alert" className="m-0 text-err-text text-sm">
            {tr.errorText(error)}
          </p>
        ) : null}
      </ModalBody>
      <ModalFooter>
        <Button ref={safe} variant="ghost" disabled={busy} onClick={onClose}>
          {copy.keep}
        </Button>
        <Button variant="danger" disabled={busy} aria-busy={busy} onClick={() => void confirm(deleteFiles)}>
          <Trash2 {...ICON} />
          {copy.confirm}
        </Button>
      </ModalFooter>
    </Modal>
  );
}

/**
 * Cancel / remove confirm (DESIGN §3, T003): alert modal, focus starts on the safe button, Enter never confirms,
 * "Delete files" unchecked by default → `download_remove { deleteFiles }`. Errors stay inside the dialog.
 */
export function RemoveDialog({ request, onClose }: { request: RemoveRequest | null; onClose: () => void }) {
  return request ? <ConfirmContent key={request.d.id} request={request} onClose={onClose} /> : null;
}
