import type { AppError, AppNotice, Incoming } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export interface Alert {
  id: number;
  error: AppError;
}

export interface NoticesSlice {
  /** Core notices (`app:notice` + bootstrap), one per code. */
  notices: AppNotice[];
  /** Links/torrents handed in from outside, waiting for the add-download flow. */
  incoming: Incoming[];
  /** Failed actions without an inline place to show the reason. */
  alerts: Alert[];
  setNotices: (notices: AppNotice[]) => void;
  addNotice: (notice: AppNotice) => void;
  dismissNotice: (code: AppNotice["code"]) => void;
  addIncoming: (items: Incoming[]) => void;
  takeIncoming: () => Incoming[];
  reportError: (error: AppError) => void;
  dismissAlert: (id: number) => void;
}

const MAX_ALERTS = 3;
let nextAlertId = 1;

export const createNoticesSlice: StateCreator<AppState, [], [], NoticesSlice> = (set, get) => ({
  notices: [],
  incoming: [],
  alerts: [],
  setNotices: (notices) => set({ notices }),
  addNotice: (notice) =>
    set((s) => ({ notices: [...s.notices.filter((n) => n.code !== notice.code), notice] })),
  dismissNotice: (code) => set((s) => ({ notices: s.notices.filter((n) => n.code !== code) })),
  addIncoming: (items) => set((s) => ({ incoming: [...s.incoming, ...items] })),
  takeIncoming: () => {
    const items = get().incoming;
    set({ incoming: [] });
    return items;
  },
  reportError: (error) =>
    set((s) => ({ alerts: [...s.alerts, { id: nextAlertId++, error }].slice(-MAX_ALERTS) })),
  dismissAlert: (id) => set((s) => ({ alerts: s.alerts.filter((a) => a.id !== id) })),
});
