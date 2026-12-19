import type { AppError } from "@contracts";
import type { StateCreator } from "zustand";
import type { AppState } from "./types";

export type BootStatus = "loading" | "ready" | "error";

export interface BootSlice {
  boot: { status: BootStatus; error: AppError | null; version: string | null };
  setBoot: (boot: BootSlice["boot"]) => void;
}

export const createBootSlice: StateCreator<AppState, [], [], BootSlice> = (set) => ({
  boot: { status: "loading", error: null, version: null },
  setBoot: (boot) => set({ boot }),
});
