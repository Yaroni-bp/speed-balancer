import type { StatsTick } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export interface LiveSlice {
  /** Latest `stats:tick`; null until the first one (nothing moving yet). */
  live: StatsTick | null;
  setLive: (tick: StatsTick) => void;
}

export const createLiveSlice: StateCreator<AppState, [], [], LiveSlice> = (set) => ({
  live: null,
  setLive: (live) => set({ live }),
});
