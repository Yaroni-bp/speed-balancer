import type { DownloadId, DownloadSummary } from "@contracts";
import { useMemo, useState } from "react";

const NONE: ReadonlySet<DownloadId> = new Set();

export interface Selection {
  ids: ReadonlySet<DownloadId>;
  /** Selected rows among the visible ones: removed or filtered-out ids drop out on their own. */
  items: DownloadSummary[];
  toggle: (id: DownloadId) => void;
  /** Select-all: every visible row, or none when all are already selected. */
  toggleAll: () => void;
  clear: () => void;
}

/** Row selection for the list page (FR-032); cleared by the page on tab/search change and Esc. */
export function useSelection(visible: readonly DownloadSummary[]): Selection {
  const [ids, setIds] = useState<ReadonlySet<DownloadId>>(NONE);
  const items = useMemo(() => visible.filter((d) => ids.has(d.id)), [visible, ids]);
  const allSelected = visible.length > 0 && items.length === visible.length;
  return {
    ids,
    items,
    toggle: (id) =>
      setIds((prev) => {
        const next = new Set(prev);
        if (!next.delete(id)) next.add(id);
        return next;
      }),
    toggleAll: () => setIds(allSelected ? NONE : new Set(visible.map((d) => d.id))),
    clear: () => setIds(NONE),
  };
}
