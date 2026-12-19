import type { Settings } from "@contracts";

export type Language = Settings["language"];

/** OS language: uk* → uk, anything else → en (FR-027). */
export function detectLanguage(): Language {
  return navigator.language.toLowerCase().startsWith("uk") ? "uk" : "en";
}
