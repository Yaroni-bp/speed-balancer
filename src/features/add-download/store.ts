import type { HandoffId } from "@contracts";
import { create } from "zustand";
import { type AddRequest, requestForText } from "./model";

interface AddDialogState {
  /** The request on screen; null = dialog closed. */
  current: AddRequest | null;
  /** Requests that arrived while a dialog was open (incoming, drops); shown one after another. */
  queue: AddRequest[];
  /** Bumps on every new request so the dialog content starts fresh. */
  seq: number;
  open: (request: AddRequest) => void;
  /** Swaps the request in place (a magnet typed in the HTTP field) — never a modal on a modal. */
  replace: (request: AddRequest) => void;
  close: () => void;
  /** Drops waiting browser offers the core no longer holds; the one on screen stays (it shows the expiry). */
  dropHandoffs: (alive: (id: HandoffId) => boolean) => void;
}

export const useAddDialog = create<AddDialogState>()((set) => ({
  current: null,
  queue: [],
  seq: 0,
  open: (request) =>
    set((s) => (s.current ? { queue: [...s.queue, request] } : { current: request, seq: s.seq + 1 })),
  replace: (request) => set((s) => ({ current: request, seq: s.seq + 1 })),
  close: () =>
    set((s) => {
      const [next = null, ...rest] = s.queue;
      return { current: next, queue: rest, seq: s.seq + 1 };
    }),
  dropHandoffs: (alive) =>
    set((s) => {
      const queue = s.queue.filter((r) => r.kind !== "handoff" || alive(r.offer.id));
      return queue.length === s.queue.length ? s : { queue };
    }),
}));

/** "Додати завантаження" and Ctrl+V: HTTP dialog with the link (empty when none), magnet → torrent dialog. */
export function openAddDialog(text = ""): void {
  useAddDialog.getState().open(requestForText(text));
}
