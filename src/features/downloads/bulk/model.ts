import type { BulkResult, DownloadBulkReq, DownloadId, DownloadState, DownloadSummary } from "@contracts";
import { invoke } from "@/shared/ipc";

type BulkAction = DownloadBulkReq["action"];
/** Bulk actions that change the state in place (the bar buttons left of the spacer). */
export type StateAction = Exclude<BulkAction, "remove">;

// Same states as the row actions. The core (`sb_core::bulk::applies`) re-checks each item under its lock.
const APPLIES: Record<StateAction, ReadonlySet<DownloadState>> = {
  pause: new Set(["downloading", "queued"]),
  resume: new Set(["paused"]),
};

/** Items Пауза / Продовжити act on; an empty list disables the button (with its reason). */
export const eligible = (action: StateAction, items: readonly DownloadSummary[]): DownloadSummary[] =>
  items.filter((d) => APPLIES[action].has(d.state));

// Mirrors `sb_core::bulk::delete_files` (A20): `checking` only follows `completed`, so its files are user data too.
const KEEPS_FILES = new Set<DownloadState>(["completed", "seeding", "checking"]);

/** Confirm split line: items to cancel (partial files deleted) · finished items whose files stay. */
export function removeSplit(items: readonly DownloadSummary[]): { cancel: number; keep: number } {
  const keep = items.filter((d) => KEEPS_FILES.has(d.state)).length;
  return { cancel: items.length - keep, keep };
}

export interface PartialResult {
  done: number;
  total: number;
}

/**
 * One `download_bulk` call for the given ids (remove: every selected one; the core re-checks each item).
 * Resolves with "Done for N of M" when some items failed, else null; rejects with the call's error.
 */
export async function sendBulk(action: BulkAction, ids: DownloadId[]): Promise<PartialResult | null> {
  const result: BulkResult = await invoke("download_bulk", { ids, action });
  if (result.failed.length === 0) return null;
  return { done: result.done, total: result.done + result.failed.length };
}
