import type { Settings } from "@contracts";
import type { StateCreator } from "zustand";
import { detectLanguage, type Language } from "@/shared/lib/language";
import type { AppState } from "./types";

export interface SettingsSlice {
  settings: Settings | null;
  /** Language before settings arrive (first paint). */
  osLanguage: Language;
  setSettings: (settings: Settings) => void;
}

export const createSettingsSlice: StateCreator<AppState, [], [], SettingsSlice> = (set) => ({
  settings: null,
  osLanguage: detectLanguage(),
  setSettings: (settings) => set({ settings }),
});

export const selectLanguage = (s: SettingsSlice): Language => s.settings?.language ?? s.osLanguage;
