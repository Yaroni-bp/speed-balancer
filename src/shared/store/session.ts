import type { Session } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export interface SessionSlice {
  session: Session | null;
  setSession: (session: Session) => void;
}

export const createSessionSlice: StateCreator<AppState, [], [], SessionSlice> = (set) => ({
  session: null,
  setSession: (session) => set({ session }),
});
