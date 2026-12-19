import type { DownloadId } from "@contracts";
import { useState } from "react";
import { toAppError } from "@/shared/ipc";
import { useAppStore } from "@/shared/store";
import { type PartialResult, type StateAction, sendBulk } from "./model";

/**
 * Bulk Пауза / Продовжити: one call at a time (no double submit). Rows update from `download:changed`;
 * a partial result goes to the toast, a failed call (e.g. preview `internal`) to the alert stack.
 */
export function useBulkState(onPartial: (partial: PartialResult) => void) {
  const reportError = useAppStore((s) => s.reportError);
  const [busy, setBusy] = useState(false);
  const run = async (action: StateAction, ids: DownloadId[]) => {
    if (busy) return;
    setBusy(true);
    try {
      const partial = await sendBulk(action, ids);
      if (partial) onPartial(partial);
    } catch (err) {
      reportError(toAppError(err));
    } finally {
      setBusy(false);
    }
  };
  return { busy, run };
}
