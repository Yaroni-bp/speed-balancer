import type { DownloadId } from "@contracts";
import { create } from "zustand";

export interface DetailsTarget {
  id: DownloadId;
  /** The row that opened the drawer; focus goes back to it on close. */
  origin: HTMLElement | null;
  /** Captured at open: once the row is removed its parent can no longer be read. */
  list: HTMLElement | null;
  /** The origin row's `data-index` (windowed list), so the row now at that index gets focus. */
  index: string | undefined;
}

interface DetailsState {
  /** The item shown in the drawer; null = closed. */
  open: DetailsTarget | null;
}

export const useDetailsStore = create<DetailsState>()(() => ({ open: null }));

/** Row body click, Enter on a row, the row menu's "Подробиці". */
export function openDetails(id: DownloadId, origin: HTMLElement | null): void {
  const list = origin?.parentElement ?? null;
  useDetailsStore.setState({ open: { id, origin, list, index: origin?.dataset.index } });
}

export function closeDetails(): void {
  useDetailsStore.setState({ open: null });
}

/** Per-row boolean so live ticks don't re-render every row: true for the drawer's origin row. */
export const useIsDetailsOrigin = (id: DownloadId): boolean => useDetailsStore((s) => s.open?.id === id);
