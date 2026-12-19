import { useState } from "react";
import type { BulkRemoveRequest } from "./BulkRemoveDialog";
import { eligible, type PartialResult, type StateAction } from "./model";
import { showPartial } from "./partial-store";
import type { Selection } from "./selection";
import { useBulkState } from "./use-bulk-state";

/** Bulk bar commands and the remove confirm for one list page; a partial result goes to the alert stack. */
export function useBulkFlow(selection: Selection) {
  const [removeRequest, setRemoveRequest] = useState<BulkRemoveRequest | null>(null);
  const state = useBulkState(showPartial);
  // Only the items the action applies to, so a mixed selection never reads as a partial failure.
  const ids = (action: StateAction) => eligible(action, selection.items).map((d) => d.id);
  return {
    busy: state.busy,
    removeRequest,
    pause: () => void state.run("pause", ids("pause")),
    resume: () => void state.run("resume", ids("resume")),
    askRemove: (returnTo: HTMLElement | null) => setRemoveRequest({ items: selection.items, returnTo }),
    closeRemove: () => setRemoveRequest(null),
    removeDone: (result: PartialResult | null) => {
      setRemoveRequest(null);
      if (result) showPartial(result);
    },
  };
}
