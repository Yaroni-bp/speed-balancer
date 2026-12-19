import type { DownloadId, DownloadSummary } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export interface DownloadsSlice {
  /** Newest first (by `addedAt`), as the list shows them. */
  downloads: DownloadSummary[];
  setDownloads: (downloads: DownloadSummary[]) => void;
  upsertDownload: (download: DownloadSummary) => void;
  removeDownload: (id: DownloadId) => void;
}

const newestFirst = (a: DownloadSummary, b: DownloadSummary) => b.addedAt - a.addedAt;

function upsert(list: DownloadSummary[], item: DownloadSummary): DownloadSummary[] {
  const index = list.findIndex((d) => d.id === item.id);
  if (index < 0) return [item, ...list].sort(newestFirst);
  const next = list.slice();
  next[index] = item;
  return next;
}

export const createDownloadsSlice: StateCreator<AppState, [], [], DownloadsSlice> = (set) => ({
  downloads: [],
  setDownloads: (downloads) => set({ downloads: downloads.slice().sort(newestFirst) }),
  upsertDownload: (download) => set((s) => ({ downloads: upsert(s.downloads, download) })),
  removeDownload: (id) => set((s) => ({ downloads: s.downloads.filter((d) => d.id !== id) })),
});
