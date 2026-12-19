import type { Autostart, BrowserIntegration, HandoffId, HandoffOffer, ScheduleStatus } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

/** v2 system state from `Bootstrap` and its events: schedule, autostart, browser extension, pending handoffs. */
export interface IntegrationsSlice {
  scheduleStatus: ScheduleStatus | null;
  autostart: Autostart | null;
  browser: BrowserIntegration | null;
  /** Offers waiting for the New-download dialog, oldest first. */
  handoffs: HandoffOffer[];
  setScheduleStatus: (status: ScheduleStatus) => void;
  /** Applies `autostart_get` / `autostart_set` results. */
  setAutostart: (autostart: Autostart) => void;
  setBrowser: (browser: BrowserIntegration) => void;
  /** Bootstrap snapshot, merged with offers already queued by `app:handoff`. */
  setHandoffs: (handoffs: HandoffOffer[]) => void;
  /** `app:handoff`; an id already queued is ignored. */
  addHandoff: (offer: HandoffOffer) => void;
  removeHandoff: (id: HandoffId) => void;
}

export const createIntegrationsSlice: StateCreator<AppState, [], [], IntegrationsSlice> = (set) => ({
  scheduleStatus: null,
  autostart: null,
  browser: null,
  handoffs: [],
  setScheduleStatus: (scheduleStatus) => set({ scheduleStatus }),
  setAutostart: (autostart) => set({ autostart }),
  setBrowser: (browser) => set({ browser }),
  // An `app:handoff` may land between the core's snapshot and its arrival; keep it after the snapshot's offers.
  setHandoffs: (handoffs) =>
    set((s) => ({
      handoffs: [...handoffs, ...s.handoffs.filter((h) => !handoffs.some((b) => b.id === h.id))],
    })),
  addHandoff: (offer) =>
    set((s) => (s.handoffs.some((h) => h.id === offer.id) ? s : { handoffs: [...s.handoffs, offer] })),
  removeHandoff: (id) => set((s) => ({ handoffs: s.handoffs.filter((h) => h.id !== id) })),
});
