import { create } from "zustand";
import type { PartialResult } from "./model";

export interface PartialItem {
  id: number;
  /** Epoch ms of the result (orders it among the alert-stack toasts). */
  at: number;
  result: PartialResult;
}

// One partial toast at a time: a newer bulk result replaces the shown one.
export const usePartialToast = create<{ item: PartialItem | null }>(() => ({ item: null }));
let nextId = 1;

export function showPartial(result: PartialResult): void {
  usePartialToast.setState({ item: { id: nextId++, at: Date.now(), result } });
}

/** Stable (useToastTimer); a stale timer of a replaced toast leaves the newer one alone. */
export function dismissPartial(id: number): void {
  usePartialToast.setState((s) => (s.item?.id === id ? { item: null } : s));
}
